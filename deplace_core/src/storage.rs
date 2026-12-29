use std::{path::PathBuf, sync::Arc, time::Duration};

use futures::{Stream, stream};
use tokio::time;

/// Represents the size of a path on disk.
#[derive(Debug, Clone, Default)]
pub enum PathSize {
    #[default]
    Loading,
    Failed(Arc<String>),
    Success(u64),
}

impl std::hash::Hash for PathSize {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            PathSize::Loading => 0.hash(state),
            PathSize::Failed(_) => 1.hash(state),
            PathSize::Success(size) => size.hash(state),
        }
    }
}

/// Spawns a stream that periodically checks the size of a path on disk.
pub fn path_size_steam(path: Arc<PathBuf>) -> impl Stream<Item = PathSize> {
    let interval = time::interval(Duration::from_secs(30));

    stream::unfold((path, interval), |(path, mut interval)| async move {
        interval.tick().await;

        let size = match tokio::task::spawn_blocking({
            let path = path.clone();
            move || -> u64 {
                walkdir::WalkDir::new(path.as_ref())
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter_map(|e| e.metadata().ok())
                    .filter(|m| m.is_file())
                    .map(|m| m.len())
                    .sum()
            }
        })
        .await
        {
            Ok(size) => PathSize::Success(size),
            Err(e) => PathSize::Failed(Arc::new(e.to_string())),
        };
        Some((size, (path, interval)))
    })
}
