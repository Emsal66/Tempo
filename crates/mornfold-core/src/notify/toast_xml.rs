//! Toast XML rendering (D-08).
//!
//! The XML is written with quick-xml's `Writer`, so every attribute value and
//! text node is escaped by the library. Titles and bodies will eventually
//! carry remote text (mail subjects, monitor titles); building the XML by
//! string formatting would let that text inject `<action>` elements.

use std::borrow::Cow;

use quick_xml::Writer;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};

use super::NotifyError;
use super::spec::{ToastAudio, ToastSpec};

/// Windows shows at most five buttons; Mornfold uses at most two.
pub const MAX_BUTTONS: usize = 2;
/// Longest title in characters (including the trailing ellipsis).
pub const MAX_TITLE_CHARS: usize = 128;
/// Longest body in characters (including the trailing ellipsis).
pub const MAX_BODY_CHARS: usize = 512;
/// Longest button label in characters.
const MAX_LABEL_CHARS: usize = 40;

const ELLIPSIS: char = '…';
const PROTOCOL: (&str, &str) = ("activationType", "protocol");

/// Renders a toast as XML for `XmlDocument::LoadXml`.
pub fn toast_xml(spec: &ToastSpec) -> Result<String, NotifyError> {
    if spec.buttons.len() > MAX_BUTTONS {
        return Err(NotifyError::TooManyButtons);
    }

    let mut w = Writer::new(Vec::with_capacity(512));

    let launch = spec.launch.to_url();
    let mut toast = BytesStart::new("toast");
    toast.push_attribute(("launch", launch.as_str()));
    toast.push_attribute(PROTOCOL);
    write(&mut w, Event::Start(toast))?;

    write(&mut w, Event::Start(BytesStart::new("visual")))?;
    let mut binding = BytesStart::new("binding");
    binding.push_attribute(("template", "ToastGeneric"));
    write(&mut w, Event::Start(binding))?;
    text_element(&mut w, &clean(&spec.title, MAX_TITLE_CHARS))?;
    text_element(&mut w, &clean(&spec.body, MAX_BODY_CHARS))?;
    write(&mut w, Event::End(BytesEnd::new("binding")))?;
    write(&mut w, Event::End(BytesEnd::new("visual")))?;

    match &spec.audio {
        ToastAudio::Custom { uri } => {
            let mut audio = BytesStart::new("audio");
            audio.push_attribute(("src", uri.as_str()));
            write(&mut w, Event::Empty(audio))?;
        }
        ToastAudio::Silent => {
            let mut audio = BytesStart::new("audio");
            audio.push_attribute(("silent", "true"));
            write(&mut w, Event::Empty(audio))?;
        }
        ToastAudio::Default => {}
    }

    if !spec.buttons.is_empty() {
        write(&mut w, Event::Start(BytesStart::new("actions")))?;
        for button in &spec.buttons {
            let label = clean(&button.label, MAX_LABEL_CHARS);
            let arguments = button.link.to_url();
            let mut action = BytesStart::new("action");
            action.push_attribute(("content", label.as_ref()));
            action.push_attribute(PROTOCOL);
            action.push_attribute(("arguments", arguments.as_str()));
            write(&mut w, Event::Empty(action))?;
        }
        write(&mut w, Event::End(BytesEnd::new("actions")))?;
    }

    write(&mut w, Event::End(BytesEnd::new("toast")))?;

    String::from_utf8(w.into_inner()).map_err(|e| NotifyError::Xml(e.to_string()))
}

fn write(w: &mut Writer<Vec<u8>>, event: Event<'_>) -> Result<(), NotifyError> {
    w.write_event(event)
        .map_err(|e| NotifyError::Xml(e.to_string()))
}

fn text_element(w: &mut Writer<Vec<u8>>, content: &str) -> Result<(), NotifyError> {
    write(w, Event::Start(BytesStart::new("text")))?;
    write(w, Event::Text(BytesText::new(content)))?;
    write(w, Event::End(BytesEnd::new("text")))
}

/// Removes characters that are invalid or noisy in toast XML (C0 controls
/// except tab and newline, and the XML-forbidden U+FFFE/U+FFFF), then
/// truncates to `max_chars` characters, ending with "…" when cut.
fn clean(input: &str, max_chars: usize) -> Cow<'_, str> {
    let allowed =
        |c: char| !matches!(c, '\u{0}'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}');
    let needs_strip = !input.chars().all(allowed);
    let stripped: Cow<'_, str> = if needs_strip {
        Cow::Owned(input.chars().filter(|&c| allowed(c)).collect())
    } else {
        Cow::Borrowed(input)
    };

    if stripped.chars().count() <= max_chars {
        return stripped;
    }
    let mut out: String = stripped.chars().take(max_chars.saturating_sub(1)).collect();
    out.push(ELLIPSIS);
    Cow::Owned(out)
}
