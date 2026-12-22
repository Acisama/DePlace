use std::sync::Arc;

use deplace_core::{
    AnyProfile, DePlaceRoom, IntoAny, OwnProfile, ProfileLike,
    media::ProfileAvatars,
    member::{Member, user_data::Presence},
    room::{DePlaceRoomType, call::CallMember},
    settings::NameDecoration,
    structure::Structure,
    theme::Theme,
};

use iced::{
    Alignment, Border, Color, Element, Font,
    Length::Fill,
    Rectangle, Widget,
    alignment::{Horizontal, Vertical},
    border::{self, Radius},
    font::Weight,
    never, padding,
    widget::{
        self as w, Space, Stack, responsive, svg,
        text::{IntoFragment, LineHeight, Span},
    },
};

use crate::{
    EMPTY_WIDGET, MONO_FONT,
    common::{structure, theme},
    helpers::blend_color,
    modules::home::{
        DEFAULT_ROOM_ICON, SCREENSHARING_ICON, SPACE_ICON, SPEAKER_ICON, overlay::OverlayMediaType,
    },
};

use super::{
    ColoredRounded, CopyTextExt, IcedColorExt, PushElement, copy_button,
    corner_badge::{notch_circle, positioned},
    link,
    moving_position::moving_position,
    pan, phosphor_icon,
    polyicon::polyicon,
    render_media::{Fallback, render_thumbnail},
    weighted_text,
};

pub fn text_icon<'a, T: 'a>(
    text: impl IntoFragment<'a>,
    size: f32,
    rounding: f32,
    color: Color,
) -> Element<'a, T> {
    w::stack![
        w::container(weighted_text(text, Weight::Bold).size((size / 2.0).max(1.0)))
            .width(size)
            .height(size)
            .center(size)
            .style(move |_| w::container::Style {
                background: Some(color.scale_lightness(0.2).into()),
                text_color: Some(color),
                border: Border {
                    color,
                    width: size / 12.0,
                    radius: rounding.into(),
                },
                ..Default::default()
            }),
    ]
    .boxed()
}

pub fn unknown_icon<'a, T: 'a>(size: f32, rounding: f32, theme: Theme) -> Element<'a, T> {
    text_icon('?', size, rounding, theme.colors.error.into())
}

pub fn loading_icon<'a, T: 'a>(size: f32, rounding: f32, theme: Theme) -> Element<'a, T> {
    text_icon('#', size, rounding, theme.colors.offline.into())
}

pub fn render_avatar<'a, T: 'a + OpenMediaOverlayExt + Clone>(
    size: f32,
    rounding: f32,
    fallback: Fallback<'a, T>,
    avatar: Option<ProfileAvatars>,
    source: AnyProfile,
) -> Element<'a, T> {
    if let Some(avatar) = avatar {
        let avatar = avatar.best_fitting(size.into());
        w::mouse_area(
            w::container(
                render_thumbnail(avatar.clone(), true)
                    .fallback(fallback)
                    .width(size)
                    .height(size)
                    .radius(rounding),
            )
            .width(size)
            .height(size),
        )
        .on_middle_press(T::open_media_overlay(OverlayMediaType::avatar(
            avatar, source,
        )))
        .boxed()
    } else {
        w::container(fallback(rounding.into(), 1.0))
            .width(size)
            .height(size)
            .boxed()
    }
}

pub trait OpenProfileOverlayExt: Sized {
    fn open_profile(member: Member, bounds: Rectangle) -> Self;
}

pub trait OpenMediaOverlayExt: Sized {
    fn open_media_overlay(media: OverlayMediaType) -> Self;
}

pub trait ProfileIconExt {
    /// Renders the profile's avatar icon.
    fn render_icon<'a, T: 'a + OpenMediaOverlayExt + Clone>(&self, size: f32) -> Element<'a, T>;
}

pub trait ProfileNameExt {
    /// Renders a span of text with the profile's color.
    fn name_span<'a>(&self) -> Span<'a>;

    /// Renders the profile's name in bold using the profile's color, but without pan.
    fn render_name_still<'a, T: 'a>(&self, size: f32) -> Element<'a, T>;

    /// Renders the profile's name in bold using the profile's color.
    fn render_name<'a, T: 'a>(&self, size: f32) -> Element<'a, T>;

    /// Renders the profile's name with the normal text color, but decorated with the profile's color.
    fn render_name_decorated<'a, T: 'a>(
        &self,
        size: f32,
        decoration: NameDecoration,
        text_color: impl Into<Color>,
    ) -> Element<'a, T>;

    /// Same as [`render_name_decorated`](Self::render_name_decorated), but
    /// without the panning wrapper, for use inside lists.
    fn render_name_decorated_still<'a, T: 'a>(
        &self,
        size: f32,
        decoration: NameDecoration,
        text_color: impl Into<Color>,
    ) -> Element<'a, T>;
}

pub trait MemberRenderExt {
    /// Renders the profile's avatar icon with the user's presence indicator.
    fn render_icon_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: impl Into<Color>,
    ) -> Element<'a, T>;

    /// Render the name, but open the profile on click.
    fn render_name_with_overlay<'a, T: OpenProfileOverlayExt + 'a>(
        &self,
        text_size: f32,
    ) -> Element<'a, T>;

    /// Renders the banner column for the profile.
    fn render_banner_column<'a, T: CopyTextExt + Clone + OpenMediaOverlayExt + 'a>(
        &self,
    ) -> Element<'a, T>;
}

pub trait OwnProfileRenderExt {
    /// Renders the profile's avatar icon with the user's presence indicator.
    fn render_icon_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: impl Into<Color>,
    ) -> Element<'a, T>;
}

pub trait RoomRenderExt {
    fn render_simple_icon<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: Color,
    ) -> Element<'a, T>;

    /// Renders the icon with the user's presence indicator, if this room is a dm.
    fn render_icon_maybe_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: Color,
    ) -> Element<'a, T>;
}

impl<Profile: ProfileLike + IntoAny> ProfileIconExt for Profile {
    fn render_icon<'a, T: 'a + OpenMediaOverlayExt + Clone>(&self, size: f32) -> Element<'a, T> {
        let rounding = size * self.icon_border_radius_ratio();

        let icon = self.icon();
        let color = self.name_color();

        let fallback = Box::new(move |_, opacity| {
            polyicon(
                icon,
                size,
                color,
                color.set_lightness(0.2).scale_alpha(opacity),
            )
        });

        render_avatar(
            size,
            rounding,
            fallback,
            self.avatars(),
            self.clone().into_any(),
        )
    }
}

impl<Profile: ProfileLike> ProfileNameExt for Profile {
    fn name_span<'a>(&self) -> Span<'a> {
        name_span(self.displayname(), self.name_color().to_iced())
    }

    fn render_name<'a, T: 'a>(&self, size: f32) -> Element<'a, T> {
        pan(render_span(self.name_span(), size)).boxed()
    }

    fn render_name_still<'a, T: 'a>(&self, size: f32) -> Element<'a, T> {
        render_span(self.name_span(), size)
    }

    fn render_name_decorated<'a, T: 'a>(
        &self,
        size: f32,
        decoration: NameDecoration,
        text_color: impl Into<Color>,
    ) -> Element<'a, T> {
        render_name_decorated(
            self.displayname(),
            size,
            decoration,
            text_color.into(),
            self.name_color().into(),
        )
    }

    fn render_name_decorated_still<'a, T: 'a>(
        &self,
        size: f32,
        decoration: NameDecoration,
        text_color: impl Into<Color>,
    ) -> Element<'a, T> {
        render_name_decorated_still(
            self.displayname(),
            size,
            decoration,
            text_color.into(),
            self.name_color().into(),
        )
    }
}

impl OwnProfileRenderExt for OwnProfile {
    fn render_icon_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: impl Into<Color>,
    ) -> Element<'a, T> {
        render_presence_badge(
            self.render_icon(size),
            self.presence(),
            theme,
            structure,
            background_color.into(),
        )
    }
}

impl MemberRenderExt for Member {
    fn render_icon_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: impl Into<Color>,
    ) -> Element<'a, T> {
        render_presence_badge(
            self.render_icon(size),
            self.presence(),
            theme,
            structure,
            background_color.into(),
        )
    }

    fn render_name_with_overlay<'a, T: OpenProfileOverlayExt + 'a>(
        &self,
        text_size: f32,
    ) -> Element<'a, T> {
        let member = self.clone();

        link::link(
            self.render_name_still(text_size),
            self.name_color().to_iced(),
        )
        .on_press(move |bounds| T::open_profile(member.clone(), bounds))
        .into()
    }

    fn render_banner_column<'a, T: CopyTextExt + Clone + OpenMediaOverlayExt + 'a>(
        &self,
    ) -> Element<'a, T> {
        let theme = theme();
        let structure = structure();

        let color = self.name_color().to_iced();
        let sidebar = structure.chat.sidebar;

        let icon_size = sidebar.large_icon_size;
        let icon_gap = structure.icon_gap_ratio * icon_size;
        let bg_icon_size = icon_size + icon_gap;

        let id = self.user_id().to_string();

        w::stack![
            w::column![
                w::container("")
                    .style(move |_| w::container::Style {
                        background: Some(color.into()),
                        border: border::rounded(Radius {
                            top_left: structure.outer_border_radius,
                            top_right: structure.outer_border_radius,
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                    .width(Fill)
                    .height(sidebar.banner_height),
                Space::new().height(icon_size / 2.0),
                w::column![
                    self.render_name(structure.large_font_size),
                    Space::new().height(structure.small_gap),
                    copy_button(
                        id.clone(),
                        id,
                        theme.text.dim,
                        theme.text.normal,
                        structure.font_size
                    )
                ]
                .padding(padding::left(structure.gap))
            ],
            w::column![
                Space::new().height(sidebar.banner_height - 2.0 / 3.0 * bg_icon_size),
                w::stack![
                    w::container(
                        w::container("")
                            .width(bg_icon_size)
                            .height(bg_icon_size)
                            .style(move |_| w::container::Style {
                                background: Some(theme.solid_bg.into()),
                                border: border::rounded(bg_icon_size / 2.0),
                                ..Default::default()
                            })
                    ),
                    w::row![
                        Space::new().width(icon_gap / 2.0),
                        w::column![
                            Space::new().height(icon_gap / 2.0),
                            self.render_icon_with_presence(
                                icon_size,
                                theme,
                                structure,
                                theme.solid_bg
                            )
                        ]
                    ]
                ]
                .width(Fill)
            ]
            .padding(padding::left(structure.small_gap * 2.0 - icon_gap / 2.0))
            .width(Fill)
        ]
        .width(sidebar.width.member)
        .boxed()
    }
}

impl RoomRenderExt for DePlaceRoom {
    fn render_simple_icon<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: Color,
    ) -> Element<'a, T> {
        if let Some(member) = self.other_dm_member() {
            return member.render_icon_with_presence(size, theme, structure, background_color);
        }

        match self.room_type() {
            DePlaceRoomType::Call => {
                let icon = phosphor_icon(if self.any_is_screensharing() {
                    SCREENSHARING_ICON
                } else {
                    SPEAKER_ICON
                })
                .size(size);

                if self.has_call() {
                    icon.color(theme.colors.success).into()
                } else {
                    icon.into()
                }
            }
            DePlaceRoomType::Space => phosphor_icon(SPACE_ICON).size(size).into(),
            DePlaceRoomType::Standard | DePlaceRoomType::Direct => {
                phosphor_icon(DEFAULT_ROOM_ICON).size(size).into()
            }
        }
    }

    fn render_icon_maybe_with_presence<'a, T: 'a + OpenMediaOverlayExt + Clone>(
        &self,
        size: f32,
        theme: Theme,
        structure: Structure,
        background_color: Color,
    ) -> Element<'a, T> {
        if let Some(member) = self.other_dm_member() {
            member.render_icon_with_presence(size, theme, structure, background_color)
        } else {
            self.render_icon(size)
        }
    }
}

pub fn name_span<'a>(name: String, color: impl Into<Color>) -> Span<'a> {
    w::span(name)
        .font(Font {
            weight: Weight::Bold,
            ..MONO_FONT
        })
        .color(color)
        .line_height(LineHeight::Relative(1.0))
}

pub fn render_span<'a, T: 'a>(span: Span<'a>, size: f32) -> Element<'a, T> {
    w::rich_text![span]
        .size(size)
        .align_y(Alignment::Center)
        .line_height(LineHeight::Relative(1.0))
        .boxed()
}

pub fn render_unknown_name<'a, T: Clone + 'a>(size: f32, theme: Theme) -> Element<'a, T> {
    render_span(name_span("Unknown".to_string(), theme.colors.error), size)
}

pub fn render_loading_name<'a, T: Clone + 'a>(size: f32, theme: Theme) -> Element<'a, T> {
    render_span(
        name_span("Loading...".to_string(), theme.colors.offline),
        size,
    )
}

pub fn render_name_decorated<'a, T: 'a>(
    name: String,
    size: f32,
    decoration: NameDecoration,
    text_color: Color,
    decoration_color: Color,
) -> Element<'a, T> {
    pan(render_name_decorated_still(
        name,
        size,
        decoration,
        text_color,
        decoration_color,
    ))
    .boxed()
}

/// Same as [`render_name_decorated`], but without the panning wrapper.
///
/// Rows in a list each got their own panning sub-layer, and text drawn there
/// vanished, so lists draw the names still instead.
pub fn render_name_decorated_still<'a, T: 'a>(
    name: String,
    size: f32,
    decoration: NameDecoration,
    text_color: Color,
    decoration_color: Color,
) -> Element<'a, T> {
    match decoration {
        NameDecoration::None => w::text(name)
            .size(size)
            .color(text_color)
            .font(MONO_FONT)
            .boxed(),
        NameDecoration::FirstLetter => {
            let mut chars = name.chars();
            let Some((first, rest)) = chars.next().map(|first| (first, chars.collect::<String>()))
            else {
                return Space::new().boxed();
            };

            w::rich_text![
                w::span(first).color(decoration_color),
                w::span(rest).color(text_color)
            ]
            .on_link_click(never)
            .font(MONO_FONT)
            .size(size)
            .boxed()
        }
        NameDecoration::FullColor => w::text(name)
            .size(size)
            .color(decoration_color)
            .font(MONO_FONT)
            .boxed(),
        NameDecoration::Gradient => {
            let chars = name.chars();
            let length = name.len();

            w::text::Rich::with_spans(
                chars
                    .enumerate()
                    .map(|(i, c)| {
                        let factor = i as f32 / length as f32;

                        iced::advanced::text::Span::new(c)
                            .size(size)
                            .color(blend_color(decoration_color, text_color, factor))
                    })
                    .collect::<Vec<_>>(),
            )
            .font(MONO_FONT)
            .on_link_click(never)
            .boxed()
        }
    }
}

pub fn render_presence_badge<'a, T: 'a>(
    icon: Element<'a, T>,
    presence: Presence,
    theme: Theme,
    structure: Structure,
    background_color: Color,
) -> Element<'a, T> {
    let (color, badge) = match presence {
        Presence::Offline => (
            theme.colors.offline.into(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../assets/indicators/offline.svg"
            ))
            .to_vec(),
        ),
        Presence::Unavailable => (
            theme.colors.idle.into(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../assets/indicators/idle.svg"
            ))
            .to_vec(),
        ),
        Presence::Online => (
            theme.colors.online.into(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../assets/indicators/online.svg"
            ))
            .to_vec(),
        ),
    };

    let ratio = 0.25;
    let bg_circle_size = structure.icon_gap_ratio;

    w::stack![
        icon,
        responsive(move |size| {
            let base_dim = size.width.min(size.height);
            let notch_diameter = base_dim * (ratio + bg_circle_size);
            let content_diameter = base_dim * ratio;
            let overflow = base_dim * bg_circle_size / 2.0;

            let h = Horizontal::Right;
            let v = Vertical::Bottom;

            let notch = notch_circle(notch_diameter, background_color);

            Stack::new()
                .push(positioned(notch, h, v, overflow))
                .push(positioned(
                    svg(iced::advanced::svg::Handle::from_memory(badge.clone()))
                        .width(content_diameter)
                        .height(content_diameter)
                        .style(move |_, _| w::svg::Style { color: Some(color) })
                        .boxed(),
                    h,
                    v,
                    0.0,
                ))
        })
    ]
    .boxed()
}

const MAX_ICONS: usize = 5;

pub fn render_row_of_icons<
    'a,
    T: 'a + OpenMediaOverlayExt + Clone,
    Profile: ProfileLike + IntoAny,
>(
    profiles: &[Profile],
    background_color: Color,
    icon_size: f32,
    structure: Structure,
) -> Element<'a, T> {
    render_row_of_icons_with_ids(profiles, background_color, icon_size, structure, None)
}

/// Same as [`render_row_of_icons`], but an icon whose profile has a
/// corresponding entry in `ids` (matched by index, before the overflow
/// truncation below) slides in from wherever that `id` was last drawn --
/// see [`moving_position`] -- instead of just popping into place. Meant for
/// rows where the same id can jump to a completely different row across
/// renders, e.g. a read receipt advancing to a newer message.
pub fn render_row_of_icons_with_ids<
    'a,
    T: 'a + OpenMediaOverlayExt + Clone,
    Profile: ProfileLike + IntoAny,
>(
    profiles: &[Profile],
    background_color: Color,
    icon_size: f32,
    structure: Structure,
    ids: Option<&[Arc<String>]>,
) -> Element<'a, T> {
    if profiles.is_empty() {
        return EMPTY_WIDGET.boxed();
    }

    let (profiles, overflow) = if profiles.len() > MAX_ICONS {
        (
            profiles
                .iter()
                .enumerate()
                .take(MAX_ICONS - 1)
                .collect::<Vec<(usize, &Profile)>>(),
            Some(profiles.len() - MAX_ICONS),
        )
    } else {
        (
            profiles
                .iter()
                .enumerate()
                .collect::<Vec<(usize, &Profile)>>(),
            None,
        )
    };

    let overlap = 1.0 / 3.0;
    let step = icon_size * (1.0 - overlap);
    let get_width = |index: usize| icon_size + index as f32 * step;

    let mut index = 0;
    let mut stack = Stack::new();

    let outer = structure.divider_width;
    let outer_width = icon_size + outer * 2.0;

    for (profile_index, member) in profiles.iter() {
        stack = stack.push_element(
            w::container(
                w::container("")
                    .width(outer_width)
                    .height(outer_width)
                    .colored_rounded(background_color, outer_width / 2.0),
            )
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Center)
            .padding(padding::left(index as f32 * step)),
        );
        let icon = member.render_icon(icon_size);
        let icon = match ids.and_then(|ids| ids.get(*profile_index)) {
            Some(id) => moving_position(icon, id.clone()).into(),
            None => icon,
        };
        stack = stack.push_element(
            w::container(icon)
                .width(Fill)
                .height(Fill)
                .align_x(Alignment::Start)
                .align_y(Alignment::Center)
                .padding(padding::left(index as f32 * step + outer)),
        );
        index += 1;
    }

    if let Some(overflow) = overflow {
        stack = stack.push_element(
            w::container(text_icon(
                format!("+{overflow}"),
                icon_size,
                icon_size / 2.0,
                background_color,
            ))
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Center)
            .padding(padding::left(index as f32 * step + outer)),
        );
        index += 1;
    }

    w::container(stack)
        .width(get_width(index - 1) + outer * 2.0)
        .height(outer_width)
        .center_y(outer_width)
        .boxed()
}

pub fn render_icon_with_has_speaking_circle<'a, T: 'a + OpenMediaOverlayExt + Clone>(
    member: &CallMember,
    theme: Theme,
    structure: Structure,
    icon_size: f32,
) -> Element<'a, T> {
    let gap = structure.icon_gap_ratio * icon_size / 4.0;
    let is_speaking = member.is_speaking();
    let playback_muted = member.playback_muted();

    w::container(member.render_icon(icon_size))
        .style(move |_| {
            w::container::Style::default().border(Border {
                color: if playback_muted {
                    theme.colors.error.into()
                } else if is_speaking {
                    theme.colors.success.into()
                } else {
                    Color::TRANSPARENT
                },
                width: gap,
                radius: (icon_size + gap).into(),
            })
        })
        .padding(gap * 3.0)
        .boxed()
}
