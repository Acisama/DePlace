use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use deplace_core::settings::BackgroundShader;

static START: OnceLock<Instant> = OnceLock::new();

/// Seconds since the app's first frame. Everything that animates reads its
/// time from here, so two widgets that share a pattern stay in phase.
pub(crate) fn elapsed_seconds() -> f32 {
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

static STATE: AtomicU32 = AtomicU32::new(0);
static PREV_STATE: AtomicU32 = AtomicU32::new(0);
static LAST_CHANGED_TIME: AtomicU32 = AtomicU32::new(0);

/// Publishes the loading shader's current state, so the tile blur source can
/// draw the same screen transition instead of a fixed state of its own.
pub(crate) fn set_screen_state(state: f32, prev_state: f32, last_changed_time: f32) {
    STATE.store(state.to_bits(), Ordering::Relaxed);
    PREV_STATE.store(prev_state.to_bits(), Ordering::Relaxed);
    LAST_CHANGED_TIME.store(last_changed_time.to_bits(), Ordering::Relaxed);
}

/// Returns the `(state, prev_state, last_changed_time)` most recently published
/// by [`set_screen_state`].
pub(crate) fn screen_state() -> (f32, f32, f32) {
    (
        f32::from_bits(STATE.load(Ordering::Relaxed)),
        f32::from_bits(PREV_STATE.load(Ordering::Relaxed)),
        f32::from_bits(LAST_CHANGED_TIME.load(Ordering::Relaxed)),
    )
}

static BACKGROUND: AtomicU32 = AtomicU32::new(0);

/// Publishes the background the settings ask for, as the number the shader's
/// `background` uniform expects.
pub(crate) fn set_background(shader: BackgroundShader) {
    let mode = match shader {
        BackgroundShader::Tiles => 0,
        BackgroundShader::SolidGrey => 1,
        BackgroundShader::Image => 2,
    };

    BACKGROUND.store(mode, Ordering::Relaxed);
}

/// Returns the `background` uniform value the background shader should use.
pub(crate) fn background() -> f32 {
    BACKGROUND.load(Ordering::Relaxed) as f32
}
