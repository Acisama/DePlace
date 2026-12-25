use std::time::Duration;

use deplace_core::{
    OwnProfile,
    audio::{AudioDeviceDescription, AudioThread},
    settings::SettingsSection,
};
use iced::{Alignment, Background, border::Radius, widget::popover};
use macros::iced_cache;
use sweeten::widget::radio;
use tracing::{Level, event};

use crate::{
    common::*,
    components::{
        animated_rotate,
        help_mode::SidebarHelpKey,
        profile::{OpenMediaOverlayExt, OwnProfileRenderExt, ProfileNameExt, render_span},
    },
    modules::home::{HEADPHONES_ICON, MIC_ICON, overlay::OverlayMediaType},
};

#[derive(Debug, Clone)]
pub enum AccountMessage {
    OpenSettings(SettingsSection),
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
    InputHovered(bool),
    OutputHovered(bool),
    AccountHovered(bool),
    ToggleInputPopup,
    ToggleOutputPopup,
    InputDevicesOpen(bool),
    OutputDevicesOpen(bool),
    /// A device of the input list was clicked.
    InputDeviceSelected(String),
    /// A device of the output list was clicked.
    OutputDeviceSelected(String),
}

impl HelpOverMessage for AccountMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        AccountMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for AccountMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        AccountMessage::OpenMediaOverlay(media)
    }
}

pub enum AccountAction {
    OpenSettings(SettingsSection),
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone, Debug)]
pub struct AccountView {
    #[hash]
    own_profile: OwnProfile,

    #[hash]
    input_hovered: bool,
    #[hash]
    output_hovered: bool,
    #[hash]
    account_hovered: bool,

    #[hash]
    input_popup_open: bool,
    #[hash]
    output_popup_open: bool,

    #[hash]
    input_devices_open: bool,
    #[hash]
    output_devices_open: bool,

    audio_thread: Option<AudioThread>,
}

impl ExtraHash for AccountView {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        if let Some(thread) = &self.audio_thread {
            if self.input_popup_open && self.input_devices_open {
                thread.input_devices().hash(state);
                thread.input_choice().hash(state);
            }
            if self.output_popup_open && self.output_devices_open {
                thread.output_devices().hash(state);
                thread.output_choice().hash(state);
            }
        }
    }
}

impl AccountView {
    pub fn new(state: &AppState) -> Self {
        Self {
            own_profile: state.own_profile(),
            input_hovered: false,
            output_hovered: false,
            account_hovered: false,

            input_popup_open: false,
            output_popup_open: false,

            input_devices_open: false,
            output_devices_open: false,

            audio_thread: state.audio(),
        }
    }

    /// Hands the picked device to the audio thread, which switches right
    /// away and reports back through the choice cells and the tick that the
    /// next view already listens to.
    fn select_device(&self, name: &str, is_input: bool) {
        let direction = match is_input {
            true => "input",
            false => "output",
        };

        let (Some(thread), Some(list)) = (&self.audio_thread, self.device_list(is_input)) else {
            event!(
                Level::WARN,
                "There is no audio thread yet, ignoring the {direction} device {name}. Actually,
                how did you even get here?"
            );

            return;
        };

        let Some(device) = list.iter().find(|device| device.name == name) else {
            event!(
                Level::WARN,
                "The {direction} device {name} is not in the list anymore, ignoring the pick"
            );

            return;
        };

        event!(Level::DEBUG, "Switching the {direction} device to {name}");

        let outcome = match is_input {
            true => thread.set_input_device(device.device.clone()),
            false => thread.set_output_device(device.device.clone()),
        };

        if let Err(error) = outcome {
            event!(
                Level::WARN,
                "Could not switch the {direction} device to {name}: {error:#}"
            );
        }
    }

    /// The device list of one direction, as it is right now.
    fn device_list(&self, is_input: bool) -> Option<Arc<Vec<AudioDeviceDescription>>> {
        let thread = self.audio_thread.as_ref()?;
        Some(match is_input {
            true => thread.input_devices().get(),
            false => thread.output_devices().get(),
        })
    }
}

impl IcedWidget<AccountMessage, AccountAction> for AccountView {
    fn update(&mut self, message: AccountMessage) -> Option<AccountAction> {
        match message {
            AccountMessage::OpenSettings(section) => Some(AccountAction::OpenSettings(section)),
            AccountMessage::HelpHover(key) => Some(AccountAction::HelpHover(key)),
            AccountMessage::OpenMediaOverlay(media) => Some(AccountAction::OpenMediaOverlay(media)),
            AccountMessage::ToggleInputPopup => {
                self.input_popup_open = !self.input_popup_open;
                None
            }
            AccountMessage::ToggleOutputPopup => {
                self.output_popup_open = !self.output_popup_open;
                None
            }
            AccountMessage::InputHovered(hovered) => {
                self.input_hovered = hovered;
                None
            }
            AccountMessage::OutputHovered(hovered) => {
                self.output_hovered = hovered;
                None
            }
            AccountMessage::AccountHovered(hovered) => {
                self.account_hovered = hovered;
                None
            }
            AccountMessage::InputDevicesOpen(open) => {
                self.input_devices_open = open;
                None
            }
            AccountMessage::OutputDevicesOpen(open) => {
                self.output_devices_open = open;
                None
            }
            AccountMessage::InputDeviceSelected(name) => {
                self.select_device(&name, true);
                None
            }
            AccountMessage::OutputDeviceSelected(name) => {
                self.select_device(&name, false);
                None
            }
        }
    }

    fn view(&self) -> iced::Element<'static, AccountMessage> {
        let theme = theme();
        let structure = structure();

        let help_view = HelpView::new(theme);

        let header_height = structure.header.height;
        let button_size = structure.header.button_size - structure.small_gap / 2.0;

        let audio_buttons = self.audio_thread.clone().map(|thread| {
            let input_devices = thread.input_devices().get();
            let output_devices = thread.output_devices().get();
            let input_choice = thread.input_choice().get();
            let output_choice = thread.output_choice().get();

            w::row![
                help_view
                    .call(
                        HelpKey::Sidebar(SidebarHelpKey::InputButton),
                        "Input button, press to open input settings",
                        render_audio_buttons(
                            MIC_ICON,
                            button_size,
                            true,
                            self.input_hovered,
                            self.input_popup_open,
                            self.input_devices_open,
                            input_devices,
                            input_choice.to_string(),
                            AccountMessage::InputDeviceSelected,
                            theme,
                            structure
                        )
                    )
                    .boxed(),
                help_view
                    .call(
                        HelpKey::Sidebar(SidebarHelpKey::OutputButton),
                        "Output button, press to open output settings",
                        render_audio_buttons(
                            HEADPHONES_ICON,
                            button_size,
                            false,
                            self.output_hovered,
                            self.output_popup_open,
                            self.output_devices_open,
                            output_devices,
                            output_choice.to_string(),
                            AccountMessage::OutputDeviceSelected,
                            theme,
                            structure
                        ),
                    )
                    .boxed(),
            ]
            .padding(padding::vertical(structure.small_gap))
            .spacing(structure.small_gap)
        });

        let content = floating_tile(
            theme,
            structure,
            w::container(
                w::row![
                    animated_button(
                        w::row![
                            self.own_profile.render_icon_with_presence(
                                structure.header.button_size,
                                theme,
                                structure,
                                theme.solid_bg
                            ),
                            w::column![
                                w::container(pan(render_span(
                                    self.own_profile.name_span().underline(self.account_hovered),
                                    structure.font_size,
                                )))
                                .align_bottom(Fill)
                                .width(Fill),
                                w::container(
                                    w::text(self.own_profile.presence().display_string())
                                        .color(theme.text.dim)
                                        .size(structure.small_font_size)
                                )
                                .align_top(Fill),
                            ]
                            .width(Fill)
                            .spacing(structure.small_gap / 4.0)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(structure.small_gap)
                    )
                    .width(Fill)
                    .on_enter(AccountMessage::AccountHovered(true))
                    .on_exit(AccountMessage::AccountHovered(false))
                    .on_press(AccountMessage::OpenSettings(SettingsSection::Profile)),
                    audio_buttons,
                    help_view.call(
                        HelpKey::Sidebar(SidebarHelpKey::SettingsButton),
                        "Settings button, press to open settings",
                        animated_button(animated_rotate(
                            phosphor_icon(phosphor_svgs::icon::gear::BOLD).size(button_size)
                        ))
                        .style(
                            ButtonStyle::default()
                                .standard_text_color(theme)
                                .both_borders(border::rounded(structure.inner_border_radius))
                        )
                        .on_press(AccountMessage::OpenSettings(SettingsSection::General))
                    )
                ]
                .align_y(Alignment::Center)
                .spacing(structure.small_gap),
            )
            .width(structure.sidebar.width)
            .height(structure.header.height)
            .padding(padding::horizontal(
                (header_height - structure.header.button_size) / 2.0,
            )),
        );

        help_view
            .call(
                HelpKey::Sidebar(SidebarHelpKey::Account),
                "Your account, press to open your account settings",
                content,
            )
            .radius(structure.outer_border_radius)
            .boxed()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_audio_buttons(
    main_icon: &'static str,
    button_size: f32,
    is_input: bool,
    is_hovered: bool,
    is_popup_open: bool,
    is_devices_open: bool,
    devices: Arc<Vec<AudioDeviceDescription>>,
    selected_device: String,
    on_select: fn(String) -> AccountMessage,
    theme: Theme,
    structure: Structure,
) -> impl DePlaceWidget<AccountMessage> {
    let background: Background = if is_hovered {
        theme.solid_hover_bg.blend(theme.solid_bg, 0.5).into()
    } else {
        Color::TRANSPARENT.into()
    };

    let button_style = move |border_radius| {
        ButtonStyle::default()
            .backgrounds(Some(background), Some(theme.solid_hover_bg))
            .standard_text_color(theme)
            .both_borders(border::rounded(border_radius))
    };

    let popup = is_popup_open.then(move || {
        w::mouse_area(
            w::container(
                w::column![
                    popover(
                        animated_button(w::text(if is_input {
                            "Input device"
                        } else {
                            "Output device"
                        }))
                        .on_enter(if is_input {
                            AccountMessage::InputDevicesOpen(true)
                        } else {
                            AccountMessage::OutputDevicesOpen(true)
                        })
                        .always_hoverable(true)
                        .padding(structure.small_gap)
                        .style(
                            ButtonStyle::default()
                                .with_hovered_background(theme.solid_hover_bg)
                                .standard_text_color(theme)
                                .both_borders(border::rounded(
                                    structure.semi_small_border_radius()
                                ))
                        ),
                        is_devices_open.then(|| {
                            w::mouse_area(w::row![
                                Space::new().width(structure.small_gap),
                                w::container({
                                    radio(
                                        devices.iter().find(|d| d.name == selected_device).cloned(),
                                        devices,
                                        move |d| d.name.clone(),
                                    )
                                    .on_select(move |d| on_select(d.name.clone()))
                                    .style(move |_, status| {
                                        let hovered = matches!(
                                            status,
                                            sweeten::radio::Status::Hovered { .. }
                                        );
                                        let selected = matches!(
                                            status,
                                            sweeten::radio::Status::Active { is_selected: true }
                                                | sweeten::radio::Status::Hovered {
                                                    is_selected: true
                                                }
                                        );
                                        sweeten::radio::Style {
                                            background: if hovered {
                                                theme.solid_hover_bg.into()
                                            } else {
                                                theme.solid_bg.into()
                                            },
                                            dot_background: if selected {
                                                theme.accent.into()
                                            } else {
                                                theme.solid_bg.into()
                                            },
                                            border_radius: structure
                                                .semi_small_border_radius()
                                                .into(),
                                            border_color: theme.border.into(),
                                            border_width: structure.border_thickness,
                                            dot_color: theme.solid_bg.into(),
                                            text_color: Some(theme.text.normal.into()),
                                        }
                                    })
                                    .gap(structure.small_gap)
                                    .padding(one_and_half_padding(structure.small_gap))
                                    .text_size(structure.font_size)
                                    .spacing(structure.divider_width)
                                    .animation_duration(
                                        crate::helpers::scaled_duration(
                                            Duration::from_millis(150),
                                            structure.animation_scale,
                                        )
                                        .unwrap_or_default(),
                                    )
                                })
                                .padding(structure.small_gap)
                                .colored_rounded_with_border(
                                    theme.solid_bg,
                                    structure.inner_border_radius,
                                    structure.border_thickness,
                                    theme.border,
                                )
                            ])
                            .on_enter(if is_input {
                                AccountMessage::InputDevicesOpen(true)
                            } else {
                                AccountMessage::OutputDevicesOpen(true)
                            })
                            .on_exit(if is_input {
                                AccountMessage::InputDevicesOpen(false)
                            } else {
                                AccountMessage::OutputDevicesOpen(false)
                            })
                        })
                    )
                    .position(popover::Position::Right)
                ]
                .padding(structure.small_gap)
                .spacing(structure.small_gap),
            )
            .colored_rounded_with_border(
                theme.solid_bg,
                structure.inner_border_radius,
                structure.border_thickness,
                theme.border,
            ),
        )
    });

    w::mouse_area(
        popover(
            w::row![
                animated_button(phosphor_icon(main_icon).size(button_size))
                    .style(button_style(
                        Radius::default()
                            .left(structure.inner_border_radius)
                            .right(structure.smaller_border_radius)
                    ))
                    .padding(
                        padding::vertical(structure.small_gap)
                            .horizontal(structure.small_gap / 2.0)
                    )
                    .always_hoverable(true),
                animated_button(
                    w::container(
                        phosphor_icon(phosphor_svgs::icon::caret_down::BOLD)
                            .size(button_size * 0.65)
                    )
                    .padding(structure.small_gap / 4.0)
                    .center_y(Fill)
                )
                .style(button_style(
                    Radius::default()
                        .right(structure.inner_border_radius)
                        .left(structure.smaller_border_radius)
                ))
                .on_press(if is_input {
                    AccountMessage::ToggleInputPopup
                } else {
                    AccountMessage::ToggleOutputPopup
                })
                .always_hoverable(true)
                .align_y(Alignment::Center),
            ]
            .spacing(structure.divider_width),
            popup,
        )
        .position(popover::Position::Top)
        .on_close(if is_input {
            AccountMessage::ToggleInputPopup
        } else {
            AccountMessage::ToggleOutputPopup
        }),
    )
    .on_enter(if is_input {
        AccountMessage::InputHovered(true)
    } else {
        AccountMessage::OutputHovered(true)
    })
    .on_exit(if is_input {
        AccountMessage::InputHovered(false)
    } else {
        AccountMessage::OutputHovered(false)
    })
}
