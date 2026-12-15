//! Full-window view of one screenshot: copy, show in Explorer, delete.

use std::path::{Path, PathBuf};

use iced::font::Weight;
use iced::widget::{button, column, container, image, row, space, text};
use iced::{Alignment, ContentFit, Element, Length};
use library::Item;

use super::icons::{self, icon};
use super::library::window_bar;
use super::theme::{self, SOFT};
use super::widgets::caption;
use super::{App, Message, strings};

pub fn view<'a>(app: &'a App, item: &'a Item) -> Element<'a, Message> {
    let back = button(
        row![
            icon(icons::ARROW_LEFT, 16.0, theme::WHITE),
            text(strings::back()).font(theme::font(Weight::Medium))
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(44)
    .padding([12, 18])
    .style(theme::glass_button)
    .on_press(Message::ViewerBack);

    let created = chrono::DateTime::from_timestamp_millis(item.created_ms)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    let mut facts = vec![
        strings::when(chrono::Local::now(), created),
        strings::size(item.size),
    ];
    if item.width > 0 {
        facts.push(format!("{}×{}", item.width, item.height));
    }
    let title = column![
        text(&item.title).size(22).font(theme::font(Weight::Medium)),
        caption(facts.join(" · ")),
    ]
    .spacing(4);

    let action = |label: &'a str, msg: Message| {
        button(text(label).font(theme::font(Weight::Medium)))
            .height(44)
            .padding([12, 18])
            .style(theme::glass_button)
            .on_press(msg)
    };
    let header = row![
        back,
        title,
        space().width(Length::Fill),
        action(strings::copy(), Message::CopyFile(item.id)),
        action(
            strings::show_in_explorer(),
            Message::RevealInExplorer(item.id)
        ),
        action(strings::delete(), Message::AskDelete(item.id)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let picture = image(image::Handle::from_path(&item.path))
        .content_fit(ContentFit::Contain)
        .width(Length::Fill)
        .height(Length::Fill)
        .border_radius(theme::RADIUS_THUMB);
    let mut body = column![window_bar(), header].spacing(16);
    if app.confirm == Some(item.id) {
        body = body.push(confirm_bar(item));
    }
    body.push(
        container(picture)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(8),
    )
    .width(Length::Fill)
    .into()
}

fn confirm_bar(item: &Item) -> Element<'_, Message> {
    let to_trash = button(text(strings::to_trash()).font(theme::font(Weight::Semibold)))
        .height(40)
        .padding([10, 16])
        .style(theme::primary)
        .on_press(Message::ConfirmDelete(item.id));
    let cancel = button(text(strings::cancel()))
        .height(40)
        .padding([10, 16])
        .style(theme::outline)
        .on_press(Message::CancelDelete);
    container(
        row![
            text(strings::ask_trash()).color(SOFT),
            space().width(Length::Fill),
            to_trash,
            cancel
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .style(theme::well(20.0))
    .into()
}

/// Explorer argument that opens the folder with the file selected.
pub fn reveal_arg(path: &Path) -> String {
    format!("/select,\"{}\"", path.to_string_lossy().replace('/', "\\"))
}

/// Opens Explorer with the file selected.
pub async fn reveal(path: PathBuf) {
    use std::os::windows::process::CommandExt;
    if let Err(err) = std::process::Command::new("explorer")
        .raw_arg(reveal_arg(&path))
        .spawn()
    {
        tracing::error!(error = %err, "cannot open explorer");
    }
}

/// Puts the file on the clipboard as a file (CF_HDROP), so Ctrl+V in Discord attaches it.
pub async fn copy_file(path: PathBuf) -> Result<(), String> {
    let path = path.to_string_lossy().replace('/', "\\");
    use clipboard_win::Setter;
    let _open = clipboard_win::Clipboard::new_attempts(10).map_err(|err| err.to_string())?;
    clipboard_win::formats::FileList
        .write_clipboard(&[path])
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn reveal_arg_quotes_path_with_backslashes() {
        assert_eq!(
            reveal_arg(Path::new("C:/Clips/Screenshots/Новый скин.png")),
            r#"/select,"C:\Clips\Screenshots\Новый скин.png""#
        );
    }
}
