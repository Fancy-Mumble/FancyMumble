//! The Emotes page's state: the server's own emotes, the form adding one,
//! and the one being deleted. The web UI's `EmotesAdmin`.
//!
//! The picture is chosen as a path and never read here: the engine sends
//! it. Its type is judged by its name before anything goes, so a file the
//! server would refuse is refused with a reason first.

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Context, Entity, SharedString};

use super::super::Shell;
use super::super::text_input::TextInput;
use crate::engine::{EmotesNews, NewEmote, ServerEmote};
use crate::words::t;

/// What a sentence under the form says: how the last request went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) enum Status {
    Ok(SharedString),
    Failed(SharedString),
}

/// The Emotes page.
pub(in crate::ui) struct EmotesPage {
    /// The server's emotes; `None` until it has said them.
    pub emotes: Option<Vec<ServerEmote>>,
    pub shortcode: Entity<TextInput>,
    pub alias: Entity<TextInput>,
    pub description: Entity<TextInput>,
    /// The picture chosen.
    pub file: Option<PathBuf>,
    /// Whether an emote is being added.
    pub submitting: bool,
    pub status: Option<Status>,
    /// The emote asked to be deleted, while the dialog asks whether to.
    pub deleting: Option<SharedString>,
}

impl EmotesPage {
    /// Put away what is open over the page: the dialog.
    pub(super) fn dismiss(&mut self) -> bool {
        self.deleting.take().is_some()
    }
}

/// The type of the picture at `path`, from its name, where it is one a
/// server takes.
pub(in crate::ui) fn mime_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

impl Shell {
    #[cfg(test)]
    pub(in crate::ui) fn emotes_page(&self) -> Option<&EmotesPage> {
        self.panels.admin_page.as_ref()?.emotes.as_ref()
    }

    pub(in crate::ui) fn emotes_page_mut(&mut self) -> Option<&mut EmotesPage> {
        self.panels.admin_page.as_mut()?.emotes.as_mut()
    }

    /// Make the page, and ask the server for its emotes.
    pub(super) fn open_emotes(&mut self, cx: &mut Context<Self>) {
        let field = |placeholder: SharedString, cx: &mut Context<Self>| {
            cx.new(|cx| TextInput::new(placeholder, cx))
        };
        let page = EmotesPage {
            emotes: None,
            shortcode: field("myCustom".into(), cx),
            alias: field("🤣".into(), cx),
            description: field(t!("(optional)"), cx),
            file: None,
            submitting: false,
            status: None,
            deleting: None,
        };
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.emotes = Some(page);
        }
        self.engine.list_server_emotes();
    }

    /// Choose the picture, from the system's own dialog.
    pub(super) fn choose_emote_file(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("Choose file")),
        });
        cx.spawn(async move |shell, cx| {
            let chosen = chosen.await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(page) = shell.emotes_page_mut() else {
                    return;
                };
                match chosen {
                    Ok(Ok(Some(paths))) => {
                        page.file = paths.into_iter().next().or_else(|| page.file.take());
                    }
                    Ok(Ok(None)) => {}
                    _ => page.status = Some(Status::Failed(t!("Could not open file picker."))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Add the emote the form describes, once it describes one the server
    /// would take.
    pub(super) fn add_emote(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.emotes_page_mut() else {
            return;
        };
        let refuse = |page: &mut EmotesPage, why: SharedString| {
            page.status = Some(Status::Failed(why));
        };
        let Some(path) = page.file.clone() else {
            refuse(page, t!("Please select an emote image."));
            cx.notify();
            return;
        };
        let Some(mime) = mime_of(&path) else {
            refuse(page, t!("Unsupported image type."));
            cx.notify();
            return;
        };
        let shortcode = page.shortcode.read(cx).text().trim().to_owned();
        let alias = page.alias.read(cx).text().trim().to_owned();
        let description = page.description.read(cx).text().trim().to_owned();
        if shortcode.is_empty() || alias.is_empty() {
            refuse(page, t!("Shortcode and alias emoji are required."));
            cx.notify();
            return;
        }
        page.submitting = true;
        page.status = None;
        self.engine.add_server_emote(NewEmote {
            shortcode,
            alias_emoji: alias,
            description,
            path,
            mime_type: mime.to_owned(),
        });
        cx.notify();
    }

    /// Ask whether to delete the emote `shortcode`.
    pub(super) fn ask_delete_emote(&mut self, shortcode: SharedString, cx: &mut Context<Self>) {
        if let Some(page) = self.emotes_page_mut() {
            page.deleting = Some(shortcode);
        }
        cx.notify();
    }

    /// Delete the emote the dialog asked about, or not.
    pub(super) fn answer_delete_emote(&mut self, delete: bool, cx: &mut Context<Self>) {
        let Some(shortcode) = self.emotes_page_mut().and_then(|page| page.deleting.take()) else {
            return;
        };
        if delete {
            self.engine.remove_server_emote(shortcode);
        }
        cx.notify();
    }

    /// What came of a request about the server's emotes.
    pub(super) fn emotes_news(&mut self, news: &EmotesNews, cx: &mut Context<Self>) {
        let Some(page) = self.emotes_page_mut() else {
            return;
        };
        match news {
            EmotesNews::Listed(emotes) => page.emotes = Some(emotes.clone()),
            EmotesNews::Unlisted(_) => {
                if page.emotes.is_none() {
                    page.emotes = Some(Vec::new());
                }
            }
            EmotesNews::Added(_) => {
                page.submitting = false;
                page.file = None;
                page.status = Some(Status::Ok(t!("Emote added.")));
                for field in [
                    page.shortcode.clone(),
                    page.alias.clone(),
                    page.description.clone(),
                ] {
                    field.update(cx, |input, _| input.set_text(""));
                }
            }
            EmotesNews::Removed(shortcode) => {
                page.status = Some(Status::Ok(t!(
                    "Removed :{{shortcode}}:",
                    shortcode = shortcode
                )));
            }
            EmotesNews::Failed { adding, detail } => {
                if *adding {
                    page.submitting = false;
                    page.status = Some(Status::Failed(t!(
                        "Add emote failed: {{detail}}",
                        detail = detail
                    )));
                } else {
                    page.status = Some(Status::Failed(t!(
                        "Remove failed: {{detail}}",
                        detail = detail
                    )));
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pictures_a_server_takes_are_sent() {
        assert_eq!(mime_of(Path::new("a/party.PNG")), Some("image/png"));
        assert_eq!(mime_of(Path::new("tea.jpeg")), Some("image/jpeg"));
        assert_eq!(mime_of(Path::new("logo.svg")), Some("image/svg+xml"));
        assert_eq!(mime_of(Path::new("clip.mp4")), None);
        assert_eq!(mime_of(Path::new("noextension")), None);
    }
}
