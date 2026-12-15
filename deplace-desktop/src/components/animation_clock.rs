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
