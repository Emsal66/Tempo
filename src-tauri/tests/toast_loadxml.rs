#![cfg(windows)]
//! Windows-only: the toast XML built by core loads in WinRT's
//! `XmlDocument` (T-01-14-02). Runs in the windows CI job; it never shows a
//! toast (CI runners have no interactive desktop).

use mornfold_core::notify::{
    ActAction, DeepLink, MuteDuration, Route, ToastAudio, ToastButton, ToastSpec, toast_xml,
};
use windows::Data::Xml::Dom::XmlDocument;
use windows::core::HSTRING;

const ID: &str = "01J0000000000000000000000A";

fn spec(title: &str, audio: ToastAudio) -> ToastSpec {
    ToastSpec {
        notification_id: ID.into(),
        title: title.into(),
        body: "Mornfold bildirimleri çalışıyor — ğüşıöç İ".into(),
        launch: DeepLink::Open {
            route: Route::Settings,
            notification_id: Some(ID.into()),
        },
        buttons: vec![
            ToastButton {
                label: "Aç".into(),
                link: DeepLink::Open {
                    route: Route::Settings,
                    notification_id: Some(ID.into()),
                },
            },
            ToastButton {
                label: "Sessize al".into(),
                link: DeepLink::Act {
                    action: ActAction::Mute {
                        duration: MuteDuration::OneHour,
                    },
                    notification_id: ID.into(),
                },
            },
        ],
        audio,
    }
}

fn load(spec: &ToastSpec) -> XmlDocument {
    let xml = toast_xml(spec).expect("core builds toast XML");
    let doc = XmlDocument::new().expect("XmlDocument");
    doc.LoadXml(&HSTRING::from(xml.as_str()))
        .unwrap_or_else(|e| panic!("LoadXml rejected core XML: {e}\n{xml}"));
    doc
}

#[test]
fn toast_loadxml_custom_audio() {
    let doc = load(&spec(
        "Deneme bildirimi",
        ToastAudio::Custom {
            uri: "file:///C:/Users/%C3%96mer%20%C5%9E/AppData/Local/Mornfold/sounds/mornfold-ping.wav"
                .into(),
        },
    ));
    let audio = doc
        .GetElementsByTagName(&HSTRING::from("audio"))
        .expect("audio list");
    assert_eq!(audio.Length().expect("length"), 1);
}

#[test]
fn toast_loadxml_silent() {
    let doc = load(&spec("Deneme bildirimi", ToastAudio::Silent));
    let actions = doc
        .GetElementsByTagName(&HSTRING::from("action"))
        .expect("action list");
    assert_eq!(actions.Length().expect("length"), 2);
}

#[test]
fn toast_loadxml_adversarial_title() {
    let doc = load(&spec(
        r#"</text><action activationType="protocol" arguments="mornfold://act/update"/>"#,
        ToastAudio::Default,
    ));
    let actions = doc
        .GetElementsByTagName(&HSTRING::from("action"))
        .expect("action list");
    // Only the two real buttons: the title stayed text.
    assert_eq!(actions.Length().expect("length"), 2);
}
