use std::{path::PathBuf, sync::Arc, time::Duration};

use futures::{Stream, StreamExt, stream};
use tokio::time;

/// Represents the size of a path on disk.
#[derive(Debug, Clone, Default)]
pub enum PathSize {
    #[default]
    Loading,
    Failed(Arc<String>),
    Success(u64),
}

impl PathSize {
    pub fn size(&self) -> Option<u64> {
        match self {
            PathSize::Loading => None,
            PathSize::Failed(_) => None,
            PathSize::Success(size) => Some(*size),
        }
    }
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

async fn compute_size(path: Arc<PathBuf>) -> PathSize {
    match tokio::task::spawn_blocking(move || -> u64 {
        walkdir::WalkDir::new(path.as_ref())
            .into_iter()
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
    })
    .await
    {
        Ok(size) => PathSize::Success(size),
        Err(e) => PathSize::Failed(Arc::new(e.to_string())),
    }
}

/// Checks the size of a path on disk immediately, then again every 10s.
pub fn path_size_steam(path: Arc<PathBuf>) -> impl Stream<Item = PathSize> {
    let interval = time::interval(Duration::from_secs(10));

    stream::once(compute_size(path.clone())).chain(stream::unfold(
        (path, interval),
        |(path, mut interval)| async move {
            interval.tick().await;
            let size = compute_size(path.clone()).await;
            Some((size, (path, interval)))
        },
    ))
}
