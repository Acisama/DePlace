use std::sync::{Arc, Mutex};

use deplace_core::audio::{AudioThread, MicrophoneMonitor};
use deplace_core::call::VolumeCell;
use iced::{Alignment, Length};
use tracing::{Level, event};

use crate::common::*;
use crate::components::{
    IcedWidget,
    volume_bar::{Direction, volume_bar},
};

#[derive(Debug, Clone, Default)]
pub enum AudioSectionMessage {
    #[default]
    None,
    ToggleTest,
}

pub enum AudioSectionAction {}

#[derive(Clone)]
pub struct AudioSection {
    audio: Option<AudioThread>,
    /// Held so the test keeps running while the section is redrawn.
    monitor: Arc<Mutex<Option<MicrophoneMonitor>>>,
    level: Arc<VolumeCell>,
}

impl AudioSection {
    pub fn new(audio: Option<AudioThread>) -> Self {
        Self {
            audio,
            monitor: Arc::default(),
            level: Arc::default(),
        }
    }

    fn monitor(&self) -> std::sync::MutexGuard<'_, Option<MicrophoneMonitor>> {
        self.monitor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn is_running(&self) -> bool {
        self.monitor().is_some()
    }

    /// Stops a running test, so leaving the section doesn't keep the
    /// microphone open.
    pub fn stop_test(&self) {
        self.monitor().take();
    }

    /// Starts the test, or stops it if it already runs. Opening and closing
    /// a sound device takes a moment, so the click waits for it.
    fn toggle_test(&self) {
        let mut monitor = self.monitor();

        if monitor.take().is_some() {
            return;
        }

        let Some(audio) = self.audio.clone() else {
            return;
        };

        match audio.start_microphone_monitor(Arc::clone(&self.level)) {
            Ok(started) => *monitor = Some(started),
            Err(error) => {
                event!(
                    Level::WARN,
                    "Could not start the microphone test: {error:#}"
                );
            }
        }
    }
}

impl Hash for AudioSection {
    /// Only the label depends on the section, and it flips with the test.
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.is_running().hash(state);
    }
}

impl IcedWidget<AudioSectionMessage, AudioSectionAction> for AudioSection {
    fn update(&mut self, message: AudioSectionMessage) -> Option<AudioSectionAction> {
        match message {
            AudioSectionMessage::None => None,
            AudioSectionMessage::ToggleTest => {
                self.toggle_test();
                None
            }
        }
    }

    fn view(&self) -> Element<'static, AudioSectionMessage> {
        let theme = theme();
        let structure = structure();

        let heading = w::column![
            weighted_text("Microphone test", Weight::Bold)
                .size(structure.font_size * 1.1)
                .color(theme.text.normal),
            w::text(
                "Check what you sound like to configure your volume and filters or something idk"
            )
            .size(structure.small_font_size)
            .color(theme.text.dim),
        ]
        .spacing(structure.small_gap / 2.0);

        let running = self.is_running();

        let controls: Element<'static, AudioSectionMessage> = match self.audio.clone() {
            Some(_) => w::row![
                animated_button(if running { "Stop test" } else { "Start test" })
                    .padding(one_and_half_padding(structure.small_gap))
                    .on_press(AudioSectionMessage::ToggleTest)
                    .style(ButtonStyle::from_color(
                        if running {
                            theme.colors.error
                        } else {
                            theme.colors.success
                        },
                        structure.inner_border_radius,
                        theme,
                        structure,
                    )),
                volume_bar(
                    if running {
                        self.level.clone()
                    } else {
                        Arc::new(VolumeCell::default())
                    },
                    Fill,
                    12.0,
                    Direction::Right,
                    Color::from_rgb8(0, 255, 0),
                    Color::from_rgb8(255, 0, 0),
                    if running {
                        theme.solid_bg
                    } else {
                        theme.solid_hover_bg
                    },
                    structure.smaller_border_radius,
                    theme.border,
                    structure.border_thickness,
                ),
            ]
            .spacing(structure.gap)
            .align_y(Alignment::Center)
            .boxed(),
            None => w::text("No sound device available")
                .size(structure.font_size)
                .color(theme.text.dim)
                .boxed(),
        };

        w::column![heading, controls]
            .spacing(structure.gap)
            .padding(structure.small_gap)
            .width(Length::Fill)
            .boxed()
    }
}
