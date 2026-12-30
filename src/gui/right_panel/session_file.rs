use crate::gui::app::mtime_of;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub(crate) struct SessionFile<T> {
    session: PathBuf,
    checked: Instant,
    modified: Option<SystemTime>,
    data: T,
}

impl<T> SessionFile<T> {
    pub(super) fn read<'a>(
        cache: &'a mut Option<Self>,
        session: &Path,
        name: &str,
        load: impl FnOnce(&Path) -> T,
    ) -> &'a T {
        let now = Instant::now();
        if let Some(entry) = cache.as_mut().filter(|entry| entry.session == session) {
            if entry.checked.elapsed() >= Duration::from_millis(500) {
                let path = session.join(name);
                let modified = mtime_of(&path);
                if entry.modified != modified {
                    entry.data = load(&path);
                    entry.modified = modified;
                }
                entry.checked = now;
            }
        } else {
            let path = session.join(name);
            *cache = Some(Self {
                session: session.to_owned(),
                checked: now,
                modified: mtime_of(&path),
                data: load(&path),
            });
        }
        &cache.as_ref().unwrap().data
    }
}
