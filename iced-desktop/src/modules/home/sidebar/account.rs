use deplace_core::{
    OwnProfile,
    audio::{AudioDeviceDescription, AudioThread},
};
use iced::{Alignment, border::Radius, widget::popover};
use macros::iced_cache;
use sweeten::widget::radio;

use crate::{
    common::*,
    components::{
        animated_rotate,
        help_mode::SidebarHelpKey,
        profile::{OpenMediaOverlayExt, OwnProfileRenderExt},
    },
    modules::home::{HEADPHONES_ICON, MIC_ICON, overlay::OverlayMediaType},
};

#[derive(Debug, Clone)]
pub enum AccountMessage {
    OpenSettings,
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
    InputHovered(bool),
    OutputHovered(bool),
    ToggleInputPopup,
    ToggleOutputPopup,
    InputDevicesOpen(bool),
    OutputDevicesOpen(bool),
    InputDeviceSelected(String),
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
    OpenSettings,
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
    input_popup_open: bool,
    #[hash]
    output_popup_open: bool,

    #[hash]
    input_devices_open: bool,
    #[hash]
    output_devices_open: bool,

    #[hash]
    selected_input_device: Option<String>,

    #[hash]
    selected_output_device: Option<String>,

    audio_thread: Option<AudioThread>,
}

impl ExtraHash for AccountView {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        if let Some(thread) = &self.audio_thread {
            if self.input_popup_open && self.input_devices_open {
                thread.input_devices().hash(state);
            }
            if self.output_popup_open && self.output_devices_open {
                thread.output_devices().hash(state);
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

            input_popup_open: false,
            output_popup_open: false,

            input_devices_open: false,
            output_devices_open: false,

            selected_input_device: None,
            selected_output_device: None,

            audio_thread: state.audio(),
        }
    }
}

impl IcedWidget<AccountMessage, AccountAction> for AccountView {
    fn update(&mut self, message: AccountMessage) -> Option<AccountAction> {
        match message {
            AccountMessage::OpenSettings => Some(AccountAction::OpenSettings),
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
            AccountMessage::InputDevicesOpen(open) => {
                self.input_devices_open = open;
                None
            }
            AccountMessage::OutputDevicesOpen(open) => {
                self.output_devices_open = open;
                None
            }
            AccountMessage::InputDeviceSelected(name) => {
                self.selected_input_device = Some(name);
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
                            self.selected_input_device.clone(),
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
                            self.selected_output_device.clone(),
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
                    self.own_profile.render_icon_with_presence(
                        structure.header.button_size,
                        theme,
                        structure,
                        theme.solid_bg
                    ),
                    w::column![
                        w::container(self.own_profile.render_name(structure.font_size))
                            .align_bottom(Fill),
                        w::container(
                            w::text(self.own_profile.presence().display_string())
                                .color(theme.text.dim)
                                .size(structure.small_font_size)
                        )
                        .align_top(Fill),
                    ]
                    .spacing(structure.small_gap / 4.0),
                    Space::new().width(Fill),
                    audio_buttons,
                    help_view.call(
                        HelpKey::Sidebar(SidebarHelpKey::SettingsButton),
                        "Settings button, press to open settings",
                        animated_button(animated_rotate(
                            phosphor_icon(phosphor_svgs::icon::gear::BOLD).size(button_size)
                        ))
                        .style(move |hovered| ButtonStyle {
                            background: None,
                            text_color: if hovered {
                                theme.text.normal.into()
                            } else {
                                theme.text.dim.into()
                            },
                            border: border::rounded(structure.inner_border_radius),
                            ..Default::default()
                        })
                        .on_press(AccountMessage::OpenSettings)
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
                "Your account",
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
    selected_device: Option<String>,
    theme: Theme,
    structure: Structure,
) -> impl DePlaceWidget<AccountMessage> {
    let background = if is_hovered {
        theme.solid_hover_bg.blend(theme.solid_bg, 0.5).into()
    } else {
        Color::TRANSPARENT.into()
    };

    let button_style = move |border_radius| {
        move |hovered| ButtonStyle {
            background: if hovered {
                Some(theme.solid_hover_bg.into())
            } else {
                Some(background)
            },
            text_color: if hovered {
                theme.text.normal.into()
            } else {
                theme.text.dim.into()
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border_radius,
            },
            ..Default::default()
        }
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
                        .style(move |hovered| ButtonStyle {
                            background: hovered.then_some(theme.solid_hover_bg.into()),
                            text_color: if hovered {
                                theme.text.normal.into()
                            } else {
                                theme.text.dim.into()
                            },
                            border: Border {
                                color: Color::TRANSPARENT,
                                width: 0.0,
                                radius: structure.semi_small_border_radius().into()
                            },
                            ..Default::default()
                        }),
                        is_devices_open.then(|| {
                            w::mouse_area(w::row![
                                Space::new().width(structure.small_gap),
                                w::container({
                                    radio(
                                        selected_device
                                            .and_then(|name| {
                                                devices.iter().find(|d| d.name == name)
                                            })
                                            .cloned(),
                                        devices,
                                        move |d| d.name.clone(),
                                    )
                                    .on_select(move |d| {
                                        AccountMessage::InputDeviceSelected(d.name.clone())
                                    })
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
                                            background: if selected {
                                                theme.accent.into()
                                            } else if hovered {
                                                theme.solid_hover_bg.into()
                                            } else {
                                                theme.solid_bg.into()
                                            },
                                            border_color: Color::TRANSPARENT,
                                            border_width: 0.0,
                                            dot_color: theme.colors.error.into(),
                                            text_color: Some(theme.text.normal.into()),
                                        }
                                    })
                                    .gap(structure.small_gap)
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
