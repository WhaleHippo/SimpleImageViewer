//! A single background decoder with one pending request and one completed result.
//! New requests replace queued work and invalidate both in-flight and ready results.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
};
use viewer_core::{DecodedImage, Gallery};

#[derive(Debug)]
pub struct Completed {
    pub id: u64,
    pub gallery: Option<Gallery>,
    pub image: Result<DecodedImage, String>,
}

struct Request {
    id: u64,
    kind: RequestKind,
}

enum RequestKind {
    Open(PathBuf),
    Decode(PathBuf),
}

#[derive(Default)]
struct State {
    newest: u64,
    pending: Option<Request>,
    completed: Option<Completed>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

pub struct Loader {
    shared: Arc<Shared>,
    // Dropping the handle detaches rather than joining an in-progress decoder.
    // The worker observes `stopped` before publishing or starting further work.
    _worker: thread::JoinHandle<()>,
}

impl Loader {
    pub fn new(repaint: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::spawn(repaint, perform)
    }

    fn spawn(
        repaint: impl Fn() + Send + 'static,
        mut work: impl FnMut(Request) -> Completed + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("image-decoder".into())
            .spawn(move || {
                loop {
                    let request = {
                        let state = worker_shared.lock();
                        let mut state = worker_shared
                            .ready
                            .wait_while(state, |state| !state.stopped && state.pending.is_none())
                            .unwrap_or_else(|error| error.into_inner());
                        if state.stopped {
                            break;
                        }
                        // The wait predicate guarantees that there is a pending request.
                        state.pending.take().expect("pending image request")
                    };
                    let result = work(request);
                    let publish = {
                        let mut state = worker_shared.lock();
                        if state.stopped {
                            break;
                        }
                        if result.id == state.newest {
                            state.completed = Some(result);
                            true
                        } else {
                            false
                        }
                    };
                    if publish {
                        repaint();
                    }
                }
            })?;
        Ok(Self {
            shared,
            _worker: worker,
        })
    }

    pub fn request_open(&mut self, path: PathBuf) -> u64 {
        self.request(RequestKind::Open(path))
    }

    pub fn request_decode(&mut self, path: PathBuf) -> u64 {
        self.request(RequestKind::Decode(path))
    }

    fn request(&mut self, kind: RequestKind) -> u64 {
        let id = {
            let mut state = self.shared.lock();
            state.newest = state.newest.wrapping_add(1);
            let id = state.newest;
            state.pending = Some(Request { id, kind });
            state.completed = None;
            id
        };
        self.shared.ready.notify_one();
        id
    }

    pub fn poll(&mut self) -> Option<Completed> {
        let mut state = self.shared.lock();
        state
            .completed
            .take()
            .filter(|result| result.id == state.newest)
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.stopped = true;
            state.pending = None;
            state.completed = None;
        }
        self.shared.ready.notify_one();
    }
}

fn perform(request: Request) -> Completed {
    match request.kind {
        RequestKind::Open(path) => match Gallery::open(path) {
            Ok(gallery) => {
                let image = decode_selected(Path::new(&gallery.files[gallery.index].path));
                Completed {
                    id: request.id,
                    gallery: Some(gallery),
                    image,
                }
            }
            Err(error) => Completed {
                id: request.id,
                gallery: None,
                image: Err(error.to_string()),
            },
        },
        RequestKind::Decode(path) => Completed {
            id: request.id,
            gallery: None,
            image: decode_selected(&path),
        },
    }
}

fn decode_selected(path: &Path) -> Result<DecodedImage, String> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| format!("파일을 읽을 수 없습니다: {error}"))?;
    if !metadata.file_type().is_file()
        || path
            .canonicalize()
            .map_err(|error| format!("파일을 읽을 수 없습니다: {error}"))?
            != path
    {
        return Err("파일 경로가 변경되었습니다. 이미지를 다시 열어 주세요.".into());
    }
    viewer_core::decode_image(path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc, time::Duration};
    use tempfile::tempdir;

    fn result(id: u64) -> Completed {
        Completed {
            id,
            gallery: None,
            image: Ok(DecodedImage {
                width: 1,
                height: 1,
                pixels: vec![1, 2, 3, 255],
            }),
        }
    }

    #[test]
    fn pending_requests_coalesce_and_only_latest_result_is_published() {
        let (started_tx, started_rx) = mpsc::channel();
        let (continue_tx, continue_rx) = mpsc::channel();
        let (repaint_tx, repaint_rx) = mpsc::channel();
        let mut loader = Loader::spawn(
            move || repaint_tx.send(()).unwrap(),
            move |request| {
                started_tx.send(request.id).unwrap();
                continue_rx.recv().unwrap();
                result(request.id)
            },
        )
        .unwrap();
        let first = loader.request_decode("first.png".into());
        assert_eq!(
            started_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            first
        );
        let intermediate = loader.request_decode("intermediate.png".into());
        let latest = loader.request_decode("latest.png".into());
        assert!(latest > intermediate);
        continue_tx.send(()).unwrap();
        assert_eq!(
            started_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            latest
        );
        assert!(loader.poll().is_none());
        assert!(repaint_rx.try_recv().is_err());
        continue_tx.send(()).unwrap();
        repaint_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(loader.poll().unwrap().id, latest);
        assert!(loader.poll().is_none());
        assert!(started_rx.try_recv().is_err());
    }

    #[test]
    fn new_request_discards_a_ready_result_without_waiting_for_poll() {
        let (repaint_tx, repaint_rx) = mpsc::channel();
        let (continue_tx, continue_rx) = mpsc::channel();
        let mut calls = 0;
        let mut loader = Loader::spawn(
            move || repaint_tx.send(()).unwrap(),
            move |request| {
                calls += 1;
                if calls == 2 {
                    continue_rx.recv().unwrap();
                }
                result(request.id)
            },
        )
        .unwrap();
        loader.request_decode("first.png".into());
        repaint_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let latest = loader.request_decode("second.png".into());
        assert!(loader.poll().is_none());
        continue_tx.send(()).unwrap();
        repaint_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(loader.poll().unwrap().id, latest);
    }

    #[test]
    fn drop_does_not_wait_for_an_in_progress_decode() {
        let (started_tx, started_rx) = mpsc::channel();
        let (continue_tx, continue_rx) = mpsc::channel();
        let (dropped_tx, dropped_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        let (repaint_tx, repaint_rx) = mpsc::channel();
        let mut loader = Loader::spawn(
            move || repaint_tx.send(()).unwrap(),
            move |request| {
                started_tx.send(()).unwrap();
                continue_rx.recv().unwrap();
                finished_tx.send(()).unwrap();
                result(request.id)
            },
        )
        .unwrap();
        loader.request_decode("slow.png".into());
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        thread::spawn(move || {
            drop(loader);
            dropped_tx.send(()).unwrap();
        });
        let dropped = dropped_rx.recv_timeout(Duration::from_secs(3));
        continue_tx.send(()).unwrap();
        assert!(dropped.is_ok(), "Drop waited for the decoder");
        finished_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(repaint_rx.recv_timeout(Duration::from_secs(3)).is_err());
    }

    #[test]
    fn opening_a_corrupt_file_keeps_its_gallery_for_navigation() {
        let directory = tempdir().unwrap();
        let bad = directory.path().join("photo1.png");
        fs::write(&bad, "broken PNG").unwrap();
        let good = directory.path().join("photo2.ppm");
        fs::write(&good, b"P6\n1 1\n255\n\x12\x34\x56").unwrap();
        let completed = perform(Request {
            id: 42,
            kind: RequestKind::Open(bad),
        });
        assert_eq!(completed.id, 42);
        assert!(completed.image.is_err());
        let gallery = completed.gallery.unwrap();
        assert_eq!(gallery.index, 0);
        assert_eq!(gallery.files.len(), 2);
        let next = perform(Request {
            id: 43,
            kind: RequestKind::Decode(gallery.files[1].path.clone().into()),
        });
        assert!(next.gallery.is_none());
        assert_eq!(next.image.unwrap().pixels, [0x12, 0x34, 0x56, 255]);
    }

    #[test]
    fn opening_a_missing_file_has_no_gallery() {
        let directory = tempdir().unwrap();
        let completed = perform(Request {
            id: 3,
            kind: RequestKind::Open(directory.path().join("missing.png")),
        });
        assert!(completed.gallery.is_none());
        assert!(completed.image.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn decode_rejects_a_gallery_path_replaced_with_a_symlink() {
        let directory = tempdir().unwrap();
        let selected = directory.path().join("selected.ppm");
        let target = directory.path().join("outside.ppm");
        fs::write(&selected, b"P6\n1 1\n255\n\x12\x34\x56").unwrap();
        fs::write(&target, b"P6\n1 1\n255\n\x78\x9a\xbc").unwrap();
        let gallery = Gallery::open(&selected).unwrap();
        let path = PathBuf::from(&gallery.files[gallery.index].path);
        fs::remove_file(&selected).unwrap();
        std::os::unix::fs::symlink(target, &selected).unwrap();
        assert!(decode_selected(&path).is_err());
    }
}
