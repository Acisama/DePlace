use chrono_tz::Tz;
use deplace_core::{
    settings::{DataSizeUnit, DateFormat, HourFormat},
    timeline::{Timeline, event::message::Message},
};
use iced::{
    keyboard::{self, Key::Named},
    widget::text::IntoFragment,
};
use macros::iced_cache;

use crate::{
    common::*, components::animated_button::AnimatedButton,
    modules::home::chat::timeline::message::render_message,
};

#[derive(Clone, Debug)]
pub enum ModifyItemMessage {
    None,
    Delete { reason: Option<String> },
    Pin(Arc<OwnedEventId>),
    Unpin(Arc<OwnedEventId>),
    Close,
    KeyboardEvent(keyboard::Event),
}

pub enum ModifyItemAction {
    Run(Task<()>),
    Perform(Task<ModifyItemMessage>),
    Close,
}

#[derive(Clone, Hash, Debug, PartialEq)]
enum ModifyItemKind {
    Delete,
    Pin(Arc<OwnedEventId>),
    Unpin(Arc<OwnedEventId>),
}

#[iced_cache(Clone, Debug)]
pub struct Modifymessage {
    timeline: Timeline,
    message: Arc<Message>,

    #[hash]
    kind: ModifyItemKind,

    timezone: Receiver<Tz>,
    hour_format: Receiver<HourFormat>,
    date_format: Receiver<DateFormat>,
    data_size_unit: Receiver<DataSizeUnit>,
}

impl ExtraHash for Modifymessage {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.timezone.borrow().hash(state);
        self.hour_format.borrow().hash(state);
        self.date_format.borrow().hash(state);
        self.data_size_unit.borrow().hash(state);
    }
}

impl PartialEq for Modifymessage {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
    }
}

impl Modifymessage {
    pub fn delete(timeline: Timeline, message: Arc<Message>) -> Self {
        let settings = timeline.state().settings();
        Self {
            timezone: settings.watch_timezone(),
            hour_format: settings.watch_hour_format(),
            date_format: settings.watch_date_format(),
            data_size_unit: settings.watch_data_size_unit(),

            timeline,
            message,
            kind: ModifyItemKind::Delete,
        }
    }

    pub fn pin(
        timeline: Timeline,
        event_id: Arc<OwnedEventId>,
        message: Arc<Message>,
        is_pinned: bool,
    ) -> Self {
        let settings = timeline.state().settings();
        Self {
            timezone: settings.watch_timezone(),
            hour_format: settings.watch_hour_format(),
            date_format: settings.watch_date_format(),
            data_size_unit: settings.watch_data_size_unit(),

            timeline,
            kind: if is_pinned {
                ModifyItemKind::Unpin(event_id)
            } else {
                ModifyItemKind::Pin(event_id)
            },
            message,
        }
    }
}

impl IcedWidget<ModifyItemMessage, ModifyItemAction> for Modifymessage {
    fn update(&mut self, message: ModifyItemMessage) -> Option<ModifyItemAction> {
        match message {
            ModifyItemMessage::None => None,
            ModifyItemMessage::Close => Some(ModifyItemAction::Close),
            ModifyItemMessage::Delete { reason } => {
                let timeline = self.timeline.clone();
                let identifier = self.message.identifier();
                Some(ModifyItemAction::Run(Task::future(async move {
                    if let Err(e) = timeline.redact(&identifier, reason.as_deref()).await {
                        tracing::error!("Failed to redact event: {}", e);
                    }
                })))
            }
            ModifyItemMessage::Pin(event_id) => {
                let room = self.timeline.room().clone();
                Some(ModifyItemAction::Run(Task::future(async move {
                    if let Err(e) = room.pin_event(&event_id).await {
                        tracing::error!("Failed to pin event: {}", e);
                    }
                })))
            }
            ModifyItemMessage::Unpin(event_id) => {
                let room = self.timeline.room().clone();
                Some(ModifyItemAction::Run(Task::future(async move {
                    if let Err(e) = room.unpin_event(&event_id).await {
                        tracing::error!("Failed to unpin event: {}", e);
                    }
                })))
            }
            ModifyItemMessage::KeyboardEvent(event) => {
                if let iced::keyboard::Event::KeyPressed { key, .. } = event {
                    if key == Named(keyboard::key::Named::Enter) {
                        match &self.kind {
                            ModifyItemKind::Delete => {
                                return Some(ModifyItemAction::Perform(Task::done(
                                    ModifyItemMessage::Delete { reason: None },
                                )));
                            }
                            ModifyItemKind::Pin(event_id) => {
                                return Some(ModifyItemAction::Perform(Task::done(
                                    ModifyItemMessage::Pin(event_id.clone()),
                                )));
                            }
                            ModifyItemKind::Unpin(event_id) => {
                                return Some(ModifyItemAction::Perform(Task::done(
                                    ModifyItemMessage::Unpin(event_id.clone()),
                                )));
                            }
                        }
                    }

                    if key == Named(keyboard::key::Named::Escape) {
                        return Some(ModifyItemAction::Close);
                    }
                }
                None
            }
        }
    }

    fn view(&self) -> iced::Element<'static, ModifyItemMessage> {
        let theme = theme();
        let structure = structure();

        let help_state = help_state();

        let content = render_message(
            &self.message,
            &[],
            true,
            &None,
            false,
            false,
            *self.timezone.borrow(),
            *self.hour_format.borrow(),
            *self.date_format.borrow(),
            *self.data_size_unit.borrow(),
            theme,
            structure,
            false,
            help_state,
            0,
            false,
            false,
            None,
        )
        .map_el(|_| ModifyItemMessage::None);

        let cancel_button = render_dialogue_button(
            structure,
            "Cancel",
            ModifyItemMessage::Close,
            Some(theme.background),
            theme.text.dim,
            theme.text.dim,
            theme.solid_bg,
            theme.border,
        );

        let (heading, subheading, buttons) = match &self.kind {
            ModifyItemKind::Delete => (
                "Redact Message",
                "Are you sure you want to redact this message?",
                [
                    cancel_button,
                    render_dialogue_button(
                        structure,
                        "Redact",
                        ModifyItemMessage::Delete { reason: None },
                        Some(theme.error_blended()),
                        theme.colors.error,
                        theme.colors.error,
                        theme.solid_bg,
                        theme.colors.error,
                    ),
                ],
            ),
            ModifyItemKind::Pin(event_id) => (
                "Pin Message",
                "Are you sure you want to pin this message?",
                [
                    cancel_button,
                    render_dialogue_button(
                        structure,
                        "Put a pin in it",
                        ModifyItemMessage::Pin(event_id.clone()),
                        Some(theme.pins_blended()),
                        theme.colors.pins,
                        theme.colors.pins,
                        theme.solid_bg,
                        theme.colors.pins,
                    ),
                ],
            ),
            ModifyItemKind::Unpin(event_id) => (
                "Unpin Message",
                "Are you sure you want to unpin this message?",
                [
                    cancel_button,
                    render_dialogue_button(
                        structure,
                        "Remove the pin",
                        ModifyItemMessage::Unpin(event_id.clone()),
                        Some(theme.pins_blended()),
                        theme.colors.pins,
                        theme.colors.pins,
                        theme.solid_bg,
                        theme.colors.pins,
                    ),
                ],
            ),
        };

        render_floating_dialogue(theme, structure, heading, subheading, content, buttons)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_dialogue_button<'a, Message: Clone + 'a>(
    structure: Structure,
    label: impl IntoFragment<'a>,
    message: Message,
    bg_color: Option<DePlaceColor>,
    hover_bg_color: DePlaceColor,
    text_color: DePlaceColor,
    hover_text_color: DePlaceColor,
    border_color: DePlaceColor,
) -> AnimatedButton<Message, Text<'a>> {
    animated_button(w::text(label).width(Fill).center())
        .style(
            ButtonStyle::default()
                .backgrounds(bg_color, Some(hover_bg_color))
                .text_colors(text_color, hover_text_color)
                .normal_border_on_hover(
                    border::rounded(structure.inner_border_radius)
                        .width(structure.border_thickness)
                        .color(border_color),
                    |border| border.color(hover_bg_color),
                ),
        )
        .padding(structure.small_gap)
        .width(Fill)
        .on_press(message)
}

fn render_floating_dialogue<'a, Message: Clone + 'a, Content: DePlaceWidget<Message> + 'a>(
    theme: Theme,
    structure: Structure,
    heading: impl IntoFragment<'a>,
    subheading: impl IntoFragment<'a>,
    content: Content,
    buttons: impl IntoIterator<Item = AnimatedButton<Message, Text<'a>>>,
) -> Element<'a, Message> {
    floating_tile(
        theme,
        structure,
        w::column![
            weighted_text(heading, Weight::Bold)
                .size(structure.large_font_size)
                .color(theme.text.normal),
            w::text(subheading)
                .size(structure.font_size)
                .color(theme.text.dim),
            w::container(content)
                .style(move |_| ContainerStyle {
                    background: Some(theme.solid_bg.into()),
                    border: Border {
                        color: theme.border.into(),
                        width: structure.border_thickness,
                        radius: structure.inner_border_radius.into(),
                    },
                    ..Default::default()
                })
                .padding(structure.small_gap),
            Space::new(),
            w::Row::with_children(buttons).spacing(structure.small_gap)
        ]
        .spacing(structure.small_gap)
        .padding(structure.gap),
    )
    .width(structure.modify_menu_width)
    .into()
}
