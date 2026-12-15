//! Clip settings panel: title, description, tags, favorite.

use iced::font::Weight;
use iced::widget::{
    Space, button, column, container, image, mouse_area, responsive, row, space, text, text_editor,
    text_input,
};
use iced::{Alignment, ContentFit, Element, Length};
use library::{Item, ItemId, MetaEdit};

use super::icons::{self, icon};
use super::theme::{self, INK, SOFT, mix, white};
use super::widgets::switch;
use super::{App, Message, feed, strings};

const WIDTH: f32 = 400.0;
const MARGIN: f32 = 16.0;
const SUGGESTIONS: usize = 5;
/// Widget id of the new-tag field, so it keeps focus after a tag is added.
pub const TAG_INPUT: &str = "drawer-tag-input";

/// Unsaved changes in the clip settings panel.
#[derive(Debug)]
pub struct Draft {
    pub id: ItemId,
    pub title: String,
    pub description: text_editor::Content,
    pub tags: Vec<String>,
    pub tag_input: String,
    pub favorite: bool,
    /// File name without extension: the title when the field is left empty.
    stem: String,
}

impl Draft {
    pub fn from_item(item: &Item) -> Self {
        Self {
            id: item.id,
            title: item.title.clone(),
            description: text_editor::Content::with_text(&item.description),
            tags: item.tags.clone(),
            tag_input: String::new(),
            favorite: item.favorite,
            stem: item
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    pub fn edit(&self) -> MetaEdit {
        let title = self.title.trim();
        MetaEdit {
            title: if title.is_empty() {
                self.stem.clone()
            } else {
                title.to_owned()
            },
            description: self.description.text().trim_end().to_owned(),
            tags: self.tags.clone(),
            favorite: self.favorite,
        }
    }

    /// Adds a tag (trimmed, no repeats) and clears the input.
    pub fn add_tag(&mut self, tag: &str) {
        let tag = tag.trim();
        if !tag.is_empty() && !self.tags.iter().any(|t| t == tag) {
            self.tags.push(tag.to_owned());
        }
        self.tag_input.clear();
    }
}

/// Existing tags that start with the input, most used first, without the chosen ones.
pub fn suggestions(input: &str, existing: &[(String, usize)], chosen: &[String]) -> Vec<String> {
    let needle = input.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    existing
        .iter()
        .map(|(tag, _)| tag)
        .filter(|tag| tag.to_lowercase().starts_with(&needle) && !chosen.contains(tag))
        .take(SUGGESTIONS)
        .cloned()
        .collect()
}

/// Dimmed backdrop and the panel sliding in from the right; `t` is 0 (hidden) to 1 (open).
pub fn overlay<'a>(app: &'a App, draft: &'a Draft, t: f32) -> Element<'a, Message> {
    let scrim = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::fill(theme::alpha(INK, 0.45 * t), 0.0)),
    )
    .on_press(Message::DrawerCancel);
    let slide = responsive(move |size| {
        let lead = size.width - WIDTH - MARGIN + (1.0 - t) * (WIDTH + MARGIN * 2.0);
        row![space().width(lead.max(0.0)), panel(app, draft)]
            .height(Length::Fill)
            .into()
    });
    iced::widget::stack![scrim, container(slide).padding([MARGIN, 0.0]).clip(true)].into()
}

fn panel<'a>(app: &'a App, draft: &'a Draft) -> Element<'a, Message> {
    let close = button(container(icon(icons::CLOSE, 14.0, theme::WHITE)).center(Length::Fill))
        .width(40)
        .height(40)
        .padding(0)
        .style(theme::outline)
        .on_press(Message::DrawerCancel);
    let header = row![
        text(strings::clip_settings()).size(22),
        space().width(Length::Fill),
        close
    ]
    .align_y(Alignment::Center);

    let item = feed::find(&app.items, draft.id);
    let preview_h = (WIDTH - 44.0) * 9.0 / 16.0;
    let preview: Element<'a, Message> = match item.and_then(|i| i.thumb.as_ref()) {
        Some(path) => image(image::Handle::from_path(path))
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(preview_h)
            .border_radius(18.0)
            .into(),
        None => {
            let [a, b] = item
                .and_then(feed::glow)
                .unwrap_or([theme::LINE, theme::PANEL]);
            container(Space::new())
                .width(Length::Fill)
                .height(preview_h)
                .style(theme::fill(mix(a, b, 0.5), 18.0))
                .into()
        }
    };

    let title = field(
        strings::field_title(),
        text_input("", &draft.title)
            .on_input(Message::DrawerTitle)
            .padding([12, 14])
            .size(15)
            .style(theme::field_input)
            .into(),
    );
    let description = field(
        strings::field_description(),
        text_editor(&draft.description)
            .placeholder(strings::description_placeholder())
            .on_action(Message::DrawerDescription)
            .height(88)
            .padding([12, 14])
            .size(14)
            .style(theme::field_editor)
            .into(),
    );

    let chips = draft.tags.iter().map(|tag| {
        container(
            row![
                text(tag.as_str()),
                button(container(icon(icons::X_SMALL, 10.0, SOFT)).center(Length::Fill))
                    .width(28)
                    .height(28)
                    .padding(0)
                    .style(theme::chip_x)
                    .on_press(Message::DrawerRemoveTag(tag.clone())),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .height(34)
        .padding(iced::Padding {
            top: 0.0,
            right: 4.0,
            bottom: 0.0,
            left: 12.0,
        })
        .center_y(34)
        .style(theme::fill(white(0.1), theme::PILL))
        .into()
    });
    let input = text_input(strings::new_tag_placeholder(), &draft.tag_input)
        .on_input(Message::DrawerTagInput)
        .on_submit(Message::DrawerAddTag)
        .id(TAG_INPUT)
        .padding([8, 12])
        .width(180)
        .style(theme::tag_input);
    let tag_list = row(chips.chain(std::iter::once(input.into())))
        .spacing(6)
        .wrap()
        .vertical_spacing(6);
    let existing = library::query::tag_counts(&app.items);
    let hints = suggestions(&draft.tag_input, &existing, &draft.tags);
    let mut tags = column![tag_list].spacing(8);
    if !hints.is_empty() {
        tags = tags.push(
            row(hints.into_iter().map(|tag| {
                button(text(tag.clone()).size(13).color(SOFT))
                    .padding([6, 12])
                    .style(theme::outline)
                    .on_press(Message::DrawerPickTag(tag))
                    .into()
            }))
            .spacing(6)
            .wrap(),
        );
    }
    let tags = field(strings::field_tags(), tags.into());

    let favorite = container(
        row![
            text(strings::in_favorites()),
            space().width(Length::Fill),
            switch(
                if draft.favorite { 1.0 } else { 0.0 },
                Message::DrawerFavorite
            ),
        ]
        .align_y(Alignment::Center),
    )
    .height(48)
    .padding([0, 14])
    .center_y(48)
    .style(theme::well(16.0));

    let save = button(
        container(text(strings::save()).font(theme::font(Weight::Semibold))).center(Length::Fill),
    )
    .width(Length::Fill)
    .height(48)
    .style(theme::primary)
    .on_press(Message::DrawerSave);
    let cancel = button(container(text(strings::cancel())).center_y(Length::Fill))
        .height(48)
        .padding([0, 22])
        .style(theme::outline)
        .on_press(Message::DrawerCancel);

    let body = column![
        header,
        preview,
        title,
        description,
        tags,
        favorite,
        space().height(Length::Fill),
        row![save, cancel].spacing(8),
    ]
    .spacing(18);
    // Clicks inside the panel must not reach the backdrop under it.
    mouse_area(
        container(
            iced::widget::scrollable(body)
                .spacing(6)
                .style(theme::scroll)
                .height(Length::Fill),
        )
        .width(WIDTH)
        .height(Length::Fill)
        .padding(22)
        .style(theme::drawer),
    )
    .on_press(Message::Ignore)
    .into()
}

fn field<'a>(label: &'a str, input: Element<'a, Message>) -> Element<'a, Message> {
    column![text(label).color(SOFT), input].spacing(8).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing() -> Vec<(String, usize)> {
        vec![
            ("клатч".to_owned(), 3),
            ("смешное".to_owned(), 2),
            ("класс".to_owned(), 1),
        ]
    }

    #[test]
    fn suggestions_match_start_and_skip_chosen() {
        let chosen = vec!["класс".to_owned()];
        assert_eq!(suggestions("кл", &existing(), &chosen), ["клатч"]);
    }

    #[test]
    fn suggestions_ignore_case() {
        assert_eq!(suggestions("СМЕ", &existing(), &[]), ["смешное"]);
    }

    #[test]
    fn empty_input_gives_nothing() {
        assert!(suggestions("  ", &existing(), &[]).is_empty());
    }

    fn item() -> Item {
        Item {
            id: 7,
            path: std::path::PathBuf::from("C:/c/Эйс на точке B.mp4"),
            kind: library::Kind::Video,
            title: "Эйс".into(),
            description: "Пять из пяти".into(),
            tags: vec!["клатч".into()],
            favorite: true,
            duration_ms: None,
            width: 0,
            height: 0,
            size: 0,
            modified_ms: 0,
            created_ms: 0,
            thumb: None,
            glow: None,
        }
    }

    #[test]
    fn draft_starts_from_item() {
        let draft = Draft::from_item(&item());
        let edit = draft.edit();
        assert_eq!(edit.title, "Эйс");
        assert_eq!(edit.description, "Пять из пяти");
        assert_eq!(edit.tags, ["клатч"]);
        assert!(edit.favorite);
    }

    #[test]
    fn empty_title_falls_back_to_file_name() {
        let mut draft = Draft::from_item(&item());
        draft.title = "   ".into();
        assert_eq!(draft.edit().title, "Эйс на точке B");
    }

    #[test]
    fn add_tag_trims_and_skips_duplicates() {
        let mut draft = Draft::from_item(&item());
        draft.add_tag("  рейтинг ");
        draft.add_tag("клатч");
        draft.add_tag("");
        assert_eq!(draft.tags, ["клатч", "рейтинг"]);
        assert!(draft.tag_input.is_empty());
    }

    #[test]
    fn at_most_five() {
        let many: Vec<(String, usize)> = (0..9).map(|i| (format!("tag{i}"), 1)).collect();
        assert_eq!(suggestions("tag", &many, &[]).len(), 5);
    }
}
