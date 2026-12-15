use std::{cell::RefCell, collections::HashMap, fmt::Debug, rc::Rc};

use enumset::{EnumSet, EnumSetType};
use iced::Alignment;
use indexmap::IndexMap;

use emojis::{Emoji, Group as EmojiGroup};
use sweeten::widget::list::Content;

use crate::{EMOJI_FONT, common::*, modules::home::HomeMessage};

/// Emoji cells per row within a group. Keeping this small means expanding
/// a huge group (People & Body alone has 500+ entries) only ever hands a
/// handful of cells to a single `w::grid` -- the `sweeten::list` below
/// virtualizes per-row, so only the chunk rows actually scrolled into view
/// get built, instead of laying out an entire group's emojis at once.
const CHUNK_SIZE: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RowKey {
    Header(Group),
    Chunk(Group, usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Header(Group),
    Chunk(Group, Vec<&'static Emoji>),
}

fn build_content(expanded: EnumSet<Group>) -> Content<RowKey, Row> {
    let mut rows = IndexMap::new();

    for group in Group::ALL.iter().copied() {
        rows.insert(RowKey::Header(group), Row::Header(group));

        if expanded.contains(group) {
            for (index, chunk) in group.emoji_chunks().into_iter().enumerate() {
                rows.insert(RowKey::Chunk(group, index), Row::Chunk(group, chunk));
            }
        }
    }

    Content::with_items(rows)
}

thread_local! {
    static EMOJI_CONTENT: RefCell<Content<RowKey, Row>> =
        RefCell::new(build_content(EnumSet::all()));

    static EMOJI_CHUNKS: HashMap<Group, Vec<Vec<&'static Emoji>>> = Group::ALL.iter().copied().map(|group| (group, group.emoji_chunks())).collect();
}

#[derive(Debug, Hash, PartialOrd, Ord, EnumSetType)]
pub enum Group {
    SmileysAndEmotion,
    PeopleAndBody,
    AnimalsAndNature,
    FoodAndDrink,
    TravelAndPlaces,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl From<Group> for EmojiGroup {
    fn from(group: Group) -> Self {
        match group {
            Group::SmileysAndEmotion => EmojiGroup::SmileysAndEmotion,
            Group::PeopleAndBody => EmojiGroup::PeopleAndBody,
            Group::AnimalsAndNature => EmojiGroup::AnimalsAndNature,
            Group::FoodAndDrink => EmojiGroup::FoodAndDrink,
            Group::TravelAndPlaces => EmojiGroup::TravelAndPlaces,
            Group::Activities => EmojiGroup::Activities,
            Group::Objects => EmojiGroup::Objects,
            Group::Symbols => EmojiGroup::Symbols,
            Group::Flags => EmojiGroup::Flags,
        }
    }
}

impl Group {
    fn group_icon(&self) -> &'static str {
        match self {
            Group::SmileysAndEmotion => phosphor_svgs::icon::smiley::BOLD,
            Group::PeopleAndBody => phosphor_svgs::icon::person::BOLD,
            Group::AnimalsAndNature => phosphor_svgs::icon::plant::BOLD,
            Group::FoodAndDrink => phosphor_svgs::icon::hamburger::BOLD,
            Group::TravelAndPlaces => phosphor_svgs::icon::airplane::BOLD,
            Group::Activities => phosphor_svgs::icon::game_controller::BOLD,
            Group::Objects => phosphor_svgs::icon::cube::BOLD,
            Group::Symbols => phosphor_svgs::icon::heart::BOLD,
            Group::Flags => phosphor_svgs::icon::flag::BOLD,
        }
    }

    fn emoji_chunks(&self) -> Vec<Vec<&'static Emoji>> {
        self.emojis()
            .collect::<Vec<_>>()
            .chunks(CHUNK_SIZE)
            .map(<[&'static Emoji]>::to_vec)
            .collect()
    }

    fn group_name(&self) -> &'static str {
        match self {
            Group::SmileysAndEmotion => "Smileys & Emotion",
            Group::PeopleAndBody => "People & Body",
            Group::AnimalsAndNature => "Animals & Nature",
            Group::FoodAndDrink => "Food & Drink",
            Group::TravelAndPlaces => "Travel & Places",
            Group::Activities => "Activities",
            Group::Objects => "Objects",
            Group::Symbols => "Symbols",
            Group::Flags => "Flags",
        }
    }

    fn emojis(&self) -> impl Iterator<Item = &'static Emoji> {
        EmojiGroup::from(*self).emojis()
    }

    const ALL: &[Group] = &[
        Group::SmileysAndEmotion,
        Group::PeopleAndBody,
        Group::AnimalsAndNature,
        Group::FoodAndDrink,
        Group::TravelAndPlaces,
        Group::Activities,
        Group::Objects,
        Group::Symbols,
        Group::Flags,
    ];
}

#[derive(Debug, Clone)]
pub enum EmojiPickerMessage {
    GroupToggled(Group),
    OnSelect(Box<HomeMessage>),
}

pub enum EmojiPickerAction {
    OnSelect(Box<HomeMessage>),
}

#[derive(Clone)]
pub struct EmojiPicker {
    expanded_groups: EnumSet<Group>,
    on_select: Arc<dyn Fn(Arc<String>) -> HomeMessage + Send + Sync>,
}

impl Hash for EmojiPicker {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.expanded_groups.hash(state);
    }
}

impl Debug for EmojiPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmojiPicker")
            .field("expanded_groups", &self.expanded_groups)
            .finish()
    }
}

impl EmojiPicker {
    pub fn new(on_select: impl Fn(Arc<String>) -> HomeMessage + Send + Sync + 'static) -> Self {
        Self {
            expanded_groups: EnumSet::all(),
            on_select: Arc::new(on_select),
        }
    }

    pub fn update(&mut self, message: EmojiPickerMessage) -> Option<EmojiPickerAction> {
        match message {
            EmojiPickerMessage::GroupToggled(group) => {
                let now_expanded = !self.expanded_groups.contains(group);

                if now_expanded {
                    self.expanded_groups.insert(group);
                } else {
                    self.expanded_groups.remove(group);
                }

                EMOJI_CONTENT.with_borrow_mut(|content| {
                    let Some(header_index) =
                        content.index_map().get_index_of(&RowKey::Header(group))
                    else {
                        return;
                    };

                    if now_expanded {
                        for (index, chunk) in group.emoji_chunks().into_iter().enumerate() {
                            content.insert(
                                header_index + 1 + index,
                                RowKey::Chunk(group, index),
                                Row::Chunk(group, chunk),
                            );
                        }
                    } else {
                        for _ in 0..group.emoji_chunks().len() {
                            content.remove(header_index + 1);
                        }
                    }
                });

                None
            }
            EmojiPickerMessage::OnSelect(message) => Some(EmojiPickerAction::OnSelect(message)),
        }
    }

    pub fn view(&self, theme: Theme, structure: Structure) -> Element<'static, EmojiPickerMessage> {
        let expanded_groups = self.expanded_groups;
        let on_select = self.on_select.clone();

        let list_widget = EMOJI_CONTENT.with_borrow(|content| {
            let on_select = on_select.clone();
            sweeten::list(content.clone(), move |_, _key, row: Rc<Row>| match &*row {
                Row::Header(group) => {
                    let expanded = expanded_groups.contains(*group);

                    animated_button(
                        w::row![
                            phosphor_icon(group.group_icon()).size(structure.font_size),
                            w::text(group.group_name()).size(structure.font_size),
                            w::container(EMPTY_WIDGET)
                                .width(Fill)
                                .colored_rounded(theme.border, structure.divider_width / 2.0)
                                .height(structure.divider_width),
                            phosphor_icon(if expanded {
                                phosphor_svgs::icon::caret_down::BOLD
                            } else {
                                phosphor_svgs::icon::caret_right::BOLD
                            })
                            .size(structure.font_size)
                        ]
                        .spacing(structure.small_gap)
                        .align_y(Alignment::Center),
                    )
                    .on_press(EmojiPickerMessage::GroupToggled(*group))
                    .boxed()
                }
                Row::Chunk(_, emojis) => w::grid(emojis.iter().map(|emoji| {
                    w::mouse_area(
                        w::text(emoji.as_str())
                            .size(structure.font_size)
                            .font(EMOJI_FONT)
                            .size(structure.font_size * 1.5),
                    )
                    .interaction(Interaction::Pointer)
                    .on_press(EmojiPickerMessage::OnSelect(Box::new(on_select.clone()(
                        Arc::new(emoji.to_string()),
                    ))))
                }))
                .spacing(structure.small_gap)
                .fluid(structure.font_size * 2.0)
                .boxed(),
            })
        });

        w::container(
            w::column![
                themed_scrollable(list_widget, theme, structure)
                    .width(Fill)
                    .height(Fill)
            ]
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .colored_rounded_with_border(
            theme.solid_bg,
            structure.semi_large_border_radius(),
            structure.border_thickness,
            theme.border,
        )
        .boxed()
    }
}
