//! Icon pictures for the native desktop. The shell hands them out slowly and needs a COM apartment,
//! so short-lived worker threads fetch them; nothing stays loaded once the queue is empty.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::decode;
use super::paint::Bitmap;
use crate::{icons, util};

const WORKERS: usize = 3;
/// Some shell icons aren't ready on the first request.
const TRIES: u32 = 4;
const SIZES: [u32; 9] = [16, 24, 32, 48, 64, 96, 128, 192, 256];

/// The size to ask the shell for, so the picture is only ever made smaller.
fn shell_size(px: i32) -> u32 {
    SIZES.into_iter().find(|s| *s as i32 >= px).unwrap_or(256)
}

/// One picture: whose it is, at which size (device px).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub id: String,
    pub px: i32,
}

/// Where a picture comes from.
#[derive(Clone)]
pub enum Source {
    /// the shell's icon of an item (its parsing name)
    Item(String),
    /// an image file
    File(String),
}

struct Job {
    key: Key,
    source: Source,
    version: String,
    tries: u32,
}

struct Done {
    key: Key,
    version: String,
    picture: Option<Bitmap>,
}

struct Queue {
    jobs: VecDeque<Job>,
    workers: usize,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { jobs: VecDeque::new(), workers: 0 });
static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());
/// Window told (`message`) when pictures arrived.
static NOTIFY: AtomicIsize = AtomicIsize::new(0);

struct Slot {
    version: String,
    /// None = asked for, not there yet (or the shell has none)
    picture: Option<Bitmap>,
}

/// The pictures in use, kept on the UI thread.
#[derive(Default)]
pub struct Icons {
    slots: HashMap<Key, Slot>,
}

impl Icons {
    pub fn new(notify: isize) -> Self {
        NOTIFY.store(notify, Ordering::SeqCst);
        Icons::default()
    }

    /// Fetches the picture of `id` at `px` when it is missing or its `version` changed (the old one
    /// is shown until the new one is there).
    pub fn want(&mut self, id: &str, px: i32, version: &str, source: impl FnOnce() -> Source) {
        let key = Key { id: id.to_string(), px };
        let old = match self.slots.get_mut(&key) {
            Some(s) if s.version == version => return,
            Some(s) => s.picture.take(),
            None => None,
        };
        self.slots.insert(key.clone(), Slot { version: version.to_string(), picture: old });
        enqueue(Job { key, source: source(), version: version.to_string(), tries: 0 });
    }

    pub fn peek(&self, id: &str, px: i32) -> Option<&Bitmap> {
        // a borrowed key would need a second key type; the id is short
        self.slots.get(&Key { id: id.to_string(), px })?.picture.as_ref()
    }

    /// The picture at `px`, or until it is there the closest other size.
    pub fn nearest(&self, id: &str, px: i32) -> Option<&Bitmap> {
        self.peek(id, px).or_else(|| {
            let others = self.slots.iter().filter(|(k, s)| k.id == id && s.picture.is_some());
            others.min_by_key(|(k, _)| (k.px - px).abs()).and_then(|(_, s)| s.picture.as_ref())
        })
    }

    /// Takes over the pictures that arrived, `finish`ed (scaled, shadow). Returns whose they are.
    pub fn collect(&mut self, finish: impl Fn(&Bitmap, i32) -> Bitmap) -> Vec<Key> {
        let done = std::mem::take(&mut *DONE.lock().unwrap());
        let mut changed = Vec::new();
        for d in done {
            if let Some(slot) = self.slots.get_mut(&d.key).filter(|s| s.version == d.version) {
                if let Some(p) = &d.picture {
                    slot.picture = Some(finish(p, d.key.px));
                    changed.push(d.key);
                }
            }
        }
        changed
    }

    /// The image file a picture was asked from; None = from the shell.
    #[cfg(test)]
    pub fn asked(&self, id: &str) -> Option<String> {
        // the version ends with the file (`Desk::want`)
        let (_, slot) = self.slots.iter().find(|(k, _)| k.id == id)?;
        slot.version.splitn(4, '-').nth(3).filter(|f| !f.is_empty()).map(str::to_string)
    }

    /// What was asked for, as if the shell had answered with `raw` (tests share the real queue).
    #[cfg(test)]
    pub fn answer(&mut self, raw: &Bitmap, finish: impl Fn(&Bitmap, i32) -> Bitmap) {
        for (key, s) in self.slots.iter_mut().filter(|(_, s)| s.picture.is_none()) {
            s.picture = Some(finish(raw, key.px));
        }
    }

    /// Forgets the pictures `keep` doesn't want any more.
    pub fn retain(&mut self, keep: impl Fn(&Key) -> bool) {
        self.slots.retain(|k, _| keep(k));
        self.slots.shrink_to_fit();
    }

    pub fn bytes(&self) -> usize {
        self.slots.values().filter_map(|s| s.picture.as_ref()).map(|b| b.px.len() * 4).sum()
    }

    pub fn loading(&self) -> bool {
        QUEUE.lock().unwrap().workers > 0 || !DONE.lock().unwrap().is_empty()
    }
}

fn enqueue(job: Job) {
    let mut q = QUEUE.lock().unwrap();
    q.jobs.push_back(job);
    if q.workers < WORKERS && std::thread::Builder::new().name("fe-native-icons".into()).spawn(work).is_ok() {
        q.workers += 1;
    }
}

fn work() {
    let _com = util::ComApartment::sta();
    loop {
        let job = {
            let mut q = QUEUE.lock().unwrap();
            let Some(job) = q.jobs.pop_front() else {
                // counted down under the same lock, so a job queued right now starts a new worker
                q.workers -= 1;
                return;
            };
            job
        };
        let picture = match &job.source {
            Source::File(path) => decode::icon(path, job.key.px),
            Source::Item(name) => icons::shell_pixels(name, shell_size(job.key.px)).ok().map(|(w, h, rgba)| Bitmap::from_rgba(w, h, &rgba)),
        };
        match picture {
            Some(b) => deliver(Done { key: job.key, version: job.version, picture: Some(b) }),
            None if job.tries + 1 < TRIES => {
                std::thread::sleep(Duration::from_millis(300 * (job.tries as u64 + 1)));
                QUEUE.lock().unwrap().jobs.push_back(Job { tries: job.tries + 1, ..job });
            }
            None => {}
        }
    }
}

fn deliver(d: Done) {
    let first = {
        let mut done = DONE.lock().unwrap();
        done.push(d);
        done.len() == 1
    };
    if first {
        let h = NOTIFY.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(util::hwnd_from(h)), super::WM_FE_ICONS, WPARAM(0), LPARAM(0));
            }
        }
    }
}
