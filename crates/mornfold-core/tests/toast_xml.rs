//! Toast XML builder tests (plan 01-07, D-08/D-09, threat T-01-07-02).

use mornfold_core::notify::{
    ActAction, DeepLink, MAX_BODY_CHARS, MAX_BUTTONS, MAX_TITLE_CHARS, MuteDuration, NotifyError,
    Route, ToastAudio, ToastButton, ToastSpec, toast_xml,
};
use quick_xml::Reader;
use quick_xml::events::Event;

/// A syntactically valid ULID. Not a secret.
const ID: &str = "01JD8X5Q0Z8K3M4N5P6Q7R8S9T";
const WAV: &str = "file:///C:/Users/Test/AppData/Local/Mornfold/resources/sounds/mornfold-ping.wav";

fn open(route: Route) -> DeepLink {
    DeepLink::Open {
        route,
        notification_id: Some(ID.to_owned()),
    }
}

fn mute() -> DeepLink {
    DeepLink::Act {
        action: ActAction::Mute {
            duration: MuteDuration::OneHour,
        },
        notification_id: ID.to_owned(),
    }
}

fn spec(audio: ToastAudio) -> ToastSpec {
    ToastSpec {
        notification_id: ID.to_owned(),
        title: "Mornfold".to_owned(),
        body: "Test bildirimi".to_owned(),
        launch: open(Route::Settings),
        buttons: vec![
            ToastButton {
                label: "Aç".to_owned(),
                link: open(Route::Settings),
            },
            ToastButton {
                label: "Sessize al".to_owned(),
                link: mute(),
            },
        ],
        audio,
    }
}

/// Parses the whole document with quick-xml; panics on malformed XML.
/// Returns (element names in order, text nodes in order).
fn parse_all(xml: &str) -> (Vec<String>, Vec<String>) {
    let mut reader = Reader::from_str(xml);
    let mut names = Vec::new();
    let mut texts = Vec::new();
    loop {
        match reader.read_event().expect("well-formed toast XML") {
            Event::Start(e) | Event::Empty(e) => {
                names.push(e.name().as_ref().to_owned());
            }
            Event::Text(t) => texts.push(t.xml10_content().into_owned()),
            Event::GeneralRef(r) => {
                // Entity references (&lt; etc.) arrive as separate events.
                let name: &str = r.as_ref();
                texts.push(format!("&{name};"));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    (names, texts)
}

#[test]
fn toast_basic() {
    let xml = toast_xml(&spec(ToastAudio::Custom {
        uri: WAV.to_owned(),
    }))
    .unwrap();
    assert!(xml.contains(r#"activationType="protocol""#));
    assert!(xml.contains("&amp;for=1h"));
    assert_eq!(xml.matches("<action ").count(), 2);
    assert!(xml.contains(&format!(r#"<audio src="{WAV}"/>"#)));
    parse_all(&xml);
    insta::assert_snapshot!("toast_basic", xml);
}

#[test]
fn toast_silent() {
    let xml = toast_xml(&spec(ToastAudio::Silent)).unwrap();
    assert!(xml.contains(r#"<audio silent="true"/>"#));
    parse_all(&xml);
    insta::assert_snapshot!("toast_silent", xml);
}

#[test]
fn toast_default_audio() {
    let mut s = spec(ToastAudio::Default);
    s.buttons.clear();
    let xml = toast_xml(&s).unwrap();
    assert!(!xml.contains("<audio"));
    assert!(!xml.contains("<actions"), "no buttons → no <actions>");
    parse_all(&xml);
    insta::assert_snapshot!("toast_default_audio", xml);
}

#[test]
fn toast_rejects_three_buttons() {
    let mut s = spec(ToastAudio::Silent);
    s.buttons.push(ToastButton {
        label: "Güncelle".to_owned(),
        link: DeepLink::Act {
            action: ActAction::Update,
            notification_id: ID.to_owned(),
        },
    });
    assert_eq!(s.buttons.len(), MAX_BUTTONS + 1);
    assert!(matches!(toast_xml(&s), Err(NotifyError::TooManyButtons)));
}

#[test]
fn toast_adversarial_title() {
    let mut s = spec(ToastAudio::Silent);
    s.title = r#"</text><action activationType="protocol" arguments="mornfold://act/update"/>"#
        .to_owned();
    s.body = r#"He said "hi" & 'bye' <b>bold</b> ]]> &amp;"#.to_owned();
    s.buttons[1].label = r#"x" activationType="foreground"#.to_owned();
    let xml = toast_xml(&s).unwrap();

    // Exactly the two real buttons, nothing injected.
    assert_eq!(xml.matches("<action ").count(), 2, "{xml}");
    assert!(xml.contains("&lt;/text&gt;"), "{xml}");
    assert!(!xml.contains("<b>"), "{xml}");
    assert!(
        xml.contains("&amp;amp;"),
        "literal &amp; must be re-escaped: {xml}"
    );
    // The quote in the label cannot close the attribute.
    assert!(!xml.contains(r#"activationType="foreground""#), "{xml}");

    let (names, _texts) = parse_all(&xml);
    assert_eq!(
        names,
        [
            "toast", "visual", "binding", "text", "text", "audio", "actions", "action", "action"
        ]
    );
}

#[test]
fn toast_truncates_and_strips_controls() {
    let mut s = spec(ToastAudio::Default);
    s.title = "ş".repeat(200);
    s.body = format!(
        "zil\u{0007}sesi\r\nikinci\tsatır\u{0000}{}",
        "b".repeat(600)
    );
    let xml = toast_xml(&s).unwrap();
    let (_names, texts) = parse_all(&xml);

    let title = &texts[0];
    assert_eq!(title.chars().count(), MAX_TITLE_CHARS);
    assert!(title.ends_with('…'));
    assert!(title.starts_with("şşş"));

    let body = &texts[1];
    assert!(!xml.contains('\u{0007}'));
    assert!(!xml.contains('\u{0000}'));
    assert!(!xml.contains('\r'));
    assert!(body.starts_with("zilsesi\nikinci\tsatır"), "{body:?}");
    assert_eq!(body.chars().count(), MAX_BODY_CHARS);
    assert!(body.ends_with('…'));
}

#[test]
fn toast_short_text_is_untouched() {
    let s = spec(ToastAudio::Default);
    let xml = toast_xml(&s).unwrap();
    let (_names, texts) = parse_all(&xml);
    assert_eq!(texts[0], "Mornfold");
    assert_eq!(texts[1], "Test bildirimi");
}
