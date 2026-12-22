use deplace_core::{
    call::{CallEncryptionState, CallStreamState, VolumeCell},
    room::call::CallMember,
    settings::NameDecoration,
    state::UserDevice,
};
use iced::{Alignment, Length, Radians, border::Radius, gradient::Linear};

use crate::{
    common::*,
    components::{
        PushElement,
        blur_background::blur,
        call_grid::call_grid,
        default_button,
        right_click::right_click,
        screen_share,
        volume_bar::{Direction, volume_bar},
    },
    modules::home::{
        FULLSCREEN_ICON, KEY_ICON, MIC_ICON, MUTE_ICON, SCREENSHARING_ICON, SPEAKER_ICON,
    },
};

use crate::modules::home::overlay::{ContextMenu, ContextMenuKind, OverlayMediaType};

use super::ChatMessage;

#[allow(clippy::too_many_arguments)]
pub fn render_call_members(
    room: DePlaceRoom,
    members: Vec<CallMember>,
    own_device: &UserDevice,
    theme: Theme,
    structure: Structure,
    direction: Direction,
    decoration: NameDecoration,
    hovered: bool,
) -> Element<'static, ChatMessage> {
    let own_in_call = room.call().own_user_device_is_in_call();
    let icon_size = structure.chat.icon_size * 2.0;
    let rounding = icon_size / 8.0;
    let gap = structure.icon_gap_ratio * icon_size / 4.0;

    let grid = || {
        let own_device = own_device.clone();

        let room_clone = room.clone();

        let cards = members.iter().cloned().map(|member| (member, false)).chain(
            members
                .iter()
                .filter(|member| member.is_screensharing())
                .cloned()
                .map(|member| (member, true)),
        );

        call_grid(
            cards,
            |(member, is_share)| ((*member.device_id).clone(), *is_share),
            move |(member, is_share)| {
                if !is_share {
                    return render_call_member(
                        member,
                        room_clone.clone(),
                        theme,
                        structure,
                        icon_size,
                        rounding,
                        gap,
                        &own_device,
                        own_in_call,
                        hovered,
                    );
                }
                // A card for a share says whose it is, with the name only
                // while the pointer is over the call area
                let plate = hovered.then(|| {
                    let name_row = w::row![
                        phosphor_icon(SCREENSHARING_ICON)
                            .color(theme.colors.success)
                            .size(structure.font_size * 1.3),
                        w::text(member.displayname())
                            .size(structure.font_size)
                            .color(theme.text.normal),
                    ]
                    .spacing(structure.small_gap)
                    .align_y(Alignment::Center);

                    name_plate(name_row, theme, structure, gap)
                });

                // Opens the share in the overlay, like a video. It sits in
                // the opposite corner from the name.
                let fullscreen = hovered.then(|| {
                    w::container(name_plate(
                        default_button(
                            phosphor_icon(FULLSCREEN_ICON)
                                .size(structure.font_size)
                                .color(theme.text.normal),
                        )
                        .on_press(ChatMessage::OpenMediaOverlay(
                            OverlayMediaType::screen_share(member.screen_share()),
                        )),
                        theme,
                        structure,
                        gap,
                    ))
                    .width(Fill)
                    .height(Fill)
                    .align_x(Alignment::End)
                    .align_y(Alignment::End)
                });

                // Black behind the picture, so the card is there to see
                // while the first frame is still on its way.
                w::stack![
                    w::container(screen_share(member.screen_share(), rounding.into()))
                        .width(Fill)
                        .height(Fill)
                        .colored_rounded(Color::BLACK, rounding),
                    plate,
                    fullscreen
                ]
                .boxed()
            },
        )
        .spacing(rounding)
        .padding(rounding)
        .height(Fill)
    };

    // The cards only show their names while the pointer is over them
    let hoverable_grid = || {
        w::mouse_area(grid())
            .on_enter(ChatMessage::HoverCallArea(true))
            .on_exit(ChatMessage::HoverCallArea(false))
    };

    // While our own join runs the overlay says how far it got
    let joining = room.call().join_progress();

    let radius = match direction {
        Direction::Right => Radius::default().left(structure.outer_border_radius),
        Direction::Left => Radius::default().right(structure.outer_border_radius),
        Direction::Top => Radius::default().bottom(structure.outer_border_radius),
        Direction::Bottom => Radius::default().top(structure.outer_border_radius),
    };

    let join_stuff = || {
        blur(
            w::container(
                w::container(
                    w::column![
                        room.render_name_decorated(
                            structure.large_font_size * 1.5,
                            decoration,
                            theme.text.normal
                        ),
                        w::text(match joining {
                            Some(step) => step.label(),
                            None if !room.has_call() => "No one is currently in this call",
                            None => "Ready to join the conversation?",
                        })
                        .size(structure.font_size)
                        .color(theme.text.normal),
                        joining.is_none().then(|| animated_button("Join Call")
                            .padding(one_and_half_padding(structure.small_gap))
                            .on_press(ChatMessage::JoinCall)
                            .style(ButtonStyle::from_color(
                                theme.colors.success,
                                structure.inner_border_radius,
                                theme,
                                structure,
                            )))
                    ]
                    .spacing(structure.small_gap)
                    .align_x(Alignment::Center),
                )
                .colored_rounded_with_border(
                    theme.solid_bg,
                    structure.inner_border_radius,
                    structure.border_thickness,
                    theme.border,
                )
                .padding(structure.small_gap),
            )
            .center(Fill),
        )
        .height(Fill)
        .width(Fill)
        .strength(theme.blur / 3.0)
        .radius(radius)
    };

    let style = move |bg| ContainerStyle {
        background: Some(bg),
        border: border::rounded(radius),
        ..Default::default()
    };

    let content = w::stack![
        w::column![
            hoverable_grid(),
            own_in_call.then(|| {
                w::row![
                    animated_button("Leave Call")
                        .padding(one_and_half_padding(structure.small_gap))
                        .on_press(ChatMessage::LeaveCall)
                        .style(ButtonStyle::from_color(
                            theme.colors.error,
                            structure.inner_border_radius,
                            theme,
                            structure,
                        ))
                ]
                .align_y(Alignment::Center)
                .padding(padding::bottom(rounding))
            })
        ]
        .align_x(Alignment::Center),
        (!own_in_call).then(|| {
            w::container(join_stuff())
                .style(move |_| style(theme.background.into()))
                .width(Fill)
                .height(Fill)
                .align_y(Alignment::Center)
        })
    ]
    .boxed();

    let call_content = w::container(
        w::container(content)
            .width(Fill)
            .height(Fill)
            .style(move |_| style(theme.solid_bg.into())),
    )
    .padding(structure.border_thickness)
    .width(Fill)
    .height(Fill);

    match direction {
        Direction::Right => w::row![
            call_content,
            divider(theme, structure.border_thickness, Fill)
        ]
        .boxed(),
        Direction::Left => w::row![
            divider(theme, structure.border_thickness, Fill),
            call_content
        ]
        .boxed(),
        Direction::Top => w::column![
            divider(theme, Fill, structure.border_thickness),
            call_content
        ]
        .boxed(),
        Direction::Bottom => w::column![
            call_content,
            divider(theme, Fill, structure.border_thickness)
        ]
        .boxed(),
    }
}

/// The small icons next to a name on a call card: a turning spinner while one
/// of the participant's audio streams is still being set up, a red icon when
/// that stream cannot arrive, and a red key when their audio cannot be
/// decrypted at all. Each icon explains itself on hover.
fn stream_badges(
    member: &CallMember,
    is_own: bool,
    theme: Theme,
    structure: Structure,
) -> Vec<Element<'static, ChatMessage>> {
    let size = structure.font_size * 1.2;
    let thickness = structure.font_size * 0.14;

    let badge = |icon: &'static str,
                 state: CallStreamState,
                 connecting: &'static str,
                 failed: &'static str| {
        if state.is_connecting() {
            Some(
                themed_tooltip_text(
                    spinner(icon, size, theme.accent, thickness),
                    connecting,
                    structure,
                    theme,
                )
                .boxed(),
            )
        } else if state == CallStreamState::Failed {
            Some(
                themed_tooltip_text(
                    phosphor_icon(icon)
                        .size(size)
                        .color(theme.colors.error)
                        .boxed(),
                    failed,
                    structure,
                    theme,
                )
                .boxed(),
            )
        } else {
            None
        }
    };

    if is_own {
        // Our own microphone and speaker each show how far the join got
        let microphone = badge(
            MIC_ICON,
            member.microphone(),
            "Connecting your microphone",
            "Your microphone is not connected",
        );
        let speaker = badge(
            SPEAKER_ICON,
            member.speaker(),
            "Connecting your speaker",
            "Your speaker is not connected",
        );

        return [microphone, speaker].into_iter().flatten().collect();
    }

    // A missing key is worse than a track that is still on its way, so the
    // warning takes the place of the spinner
    let key_missing = matches!(
        member.encryption(),
        CallEncryptionState::MissingKey
            | CallEncryptionState::EncryptionFailed
            | CallEncryptionState::DecryptionFailed
            | CallEncryptionState::InternalError
    );

    if key_missing {
        return vec![
            themed_tooltip_text(
                phosphor_icon(KEY_ICON)
                    .size(size)
                    .color(theme.colors.error)
                    .boxed(),
                "Their audio cannot be decrypted, a key is missing",
                structure,
                theme,
            )
            .boxed(),
        ];
    }

    badge(
        MIC_ICON,
        member.microphone(),
        "Connecting their microphone",
        "Their microphone did not arrive",
    )
    .into_iter()
    .collect()
}

fn divider<'a>(
    theme: Theme,
    width: impl Into<Length>,
    height: impl Into<Length>,
) -> w::Container<'a, Option<Space>> {
    w::container(EMPTY_WIDGET)
        .width(width)
        .height(height)
        .style(move |_| ContainerStyle::default().background(theme.border))
}

/// The little box at the bottom of a card: on a member card it holds the icons
/// and the name, on a shared screen only the name of who shares it.
fn name_plate(
    content: impl DePlaceWidget<ChatMessage> + 'static,
    theme: Theme,
    structure: Structure,
    gap: f32,
) -> Element<'static, ChatMessage> {
    w::container(
        w::container(content)
            .style(move |_| ContainerStyle {
                background: Some(theme.solid_bg.into()),
                border: Border {
                    color: theme.border.into(),
                    width: structure.border_thickness,
                    radius: structure.semi_small_border_radius().into(),
                },
                ..Default::default()
            })
            .padding(one_and_half_padding(structure.small_gap)),
    )
    .padding(gap * 4.0)
    .height(Fill)
    .align_y(Alignment::End)
    .boxed()
}

#[allow(clippy::too_many_arguments)]
fn render_call_member(
    member: CallMember,
    room: DePlaceRoom,
    theme: Theme,
    structure: Structure,
    icon_size: f32,
    rounding: f32,
    gap: f32,
    own_device: &UserDevice,
    own_in_call: bool,
    hovered: bool,
) -> w::Element<'static, ChatMessage> {
    let color = member.name_color().to_iced();
    let is_speaking = member.is_speaking();
    let playback_muted = member.playback_muted();
    let is_muted = member.is_muted();

    let is_own = member.is_own(own_device);

    let mut name_row = w::Row::new()
        .spacing(structure.small_gap / 2.0)
        .align_y(Alignment::Center);

    // Icons describe how the call is doing, so they stay on the card while the
    // names only appear once the pointer is over the call area
    let mut has_icon = false;

    if own_in_call && is_muted {
        has_icon = true;
        name_row = name_row.push_element(
            phosphor_icon(MUTE_ICON)
                .size(structure.font_size * 0.9)
                .color(theme.colors.error),
        );
    }

    if hovered {
        name_row = name_row.push_element(
            w::text(member.displayname())
                .size(structure.font_size)
                .color(theme.text.normal),
        );
    }

    for badge in stream_badges(&member, is_own, theme, structure) {
        has_icon = true;
        name_row = name_row.push_element(badge);
    }

    if member.is_screensharing() {
        name_row = name_row.push_element(
            w::container(
                weighted_text("LIVE", Weight::Semibold)
                    .color(theme.solid_bg)
                    .size(structure.font_size),
            )
            .padding(padding::horizontal(structure.small_gap / 2.0))
            .colored_rounded(theme.colors.error, structure.semi_small_border_radius()),
        );
    }

    if hovered && own_in_call && playback_muted {
        name_row = name_row.push_element(
            w::text("(muted by you)")
                .size(structure.font_size)
                .color(theme.text.dim),
        );
    }

    let plate = (hovered || has_icon).then(|| name_plate(name_row, theme, structure, gap));

    let has_border = playback_muted || is_speaking;

    let border_color = if own_in_call {
        if playback_muted {
            theme.colors.error.into()
        } else if is_speaking {
            theme.colors.success.into()
        } else {
            Color::TRANSPARENT
        }
    } else {
        Color::TRANSPARENT
    };

    let background = Linear::new(Radians::PI / 4.0)
        .add_stop(0.0, color.scale_lightness(0.1))
        .add_stop(0.7, color)
        .add_stop(1.0, color.scale_lightness(0.6));

    right_click(
        w::stack![
            w::container(
                w::container(
                    w::container(member.render_icon(icon_size))
                        .width(icon_size + 2.0 * gap)
                        .height(icon_size + 2.0 * gap)
                        .colored_rounded(theme.solid_bg, icon_size + 2.0 * gap)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                )
                .colored_rounded(
                    background,
                    if has_border {
                        rounding - gap * 2.0
                    } else {
                        rounding
                    }
                )
                .width(Fill)
                .height(Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
            )
            .padding(if has_border { gap * 2.5 } else { 0.0 })
            .style(move |_| ContainerStyle::default().border(Border {
                color: border_color,
                width: if has_border { gap } else { 0.0 },
                radius: rounding.into(),
            })),
            plate,
            own_in_call.then(|| w::container(volume_bar(
                if member.is_muted() {
                    Arc::new(VolumeCell::default())
                } else {
                    member.volume()
                },
                icon_size / 4.0,
                icon_size * 2.0,
                Direction::Top,
                Color::from_rgb8(0, 255, 0),
                // theme.colors.success,
                // theme.colors.error,
                Color::from_rgb8(255, 0, 0),
                if member.is_muted() {
                    theme.colors.error
                } else {
                    theme.solid_bg
                },
                structure.semi_small_border_radius(),
                theme.border,
                structure.border_thickness,
            ))
            .padding(gap * 4.0)
            .height(Fill)
            .width(Fill)
            .align_y(Alignment::End)
            .align_x(Alignment::End))
        ],
        move |position| {
            ChatMessage::ContextMenu(ContextMenu {
                position,
                direction: iced::overlay::Position::BottomLeft,
                kind: ContextMenuKind::call_participant(room.clone(), member.clone(), is_own),
            })
        },
    )
    .boxed()
}
