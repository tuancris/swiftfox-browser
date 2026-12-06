use crate::browser::UserEvent;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc,
};
use swiftfox_storage::{BookmarkItem, HistoryItem, Store, SuggestionIndex};
use tao::event_loop::EventLoopProxy;

type Snapshot = (Vec<HistoryItem>, Vec<BookmarkItem>);
type Request = (u64, String, Option<Snapshot>);

pub struct Suggestions {
    sender: mpsc::Sender<Request>,
    newest: Arc<AtomicU64>,
    revision: Option<(u64, u64)>,
}

impl Suggestions {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<Request>();
        let newest = Arc::new(AtomicU64::new(0));
        let current = newest.clone();
        std::thread::Builder::new()
            .name("swiftfox-omnibox".into())
            .spawn(move || {
                let mut index = None;
                while let Ok((request, query, snapshot)) = receiver.recv() {
                    if let Some((history, bookmarks)) = snapshot {
                        index = Some(SuggestionIndex::new(history, bookmarks));
                    }
                    if current.load(Ordering::Relaxed) != request {
                        continue;
                    }
                    let rows = index
                        .as_ref()
                        .map_or_else(Vec::new, |index| index.search(&query, 8));
                    let _ = proxy.send_event(UserEvent::Suggestions {
                        request,
                        query,
                        rows,
                    });
                }
            })?;
        Ok(Self {
            sender,
            newest,
            revision: None,
        })
    }

    pub fn cancel(&self, request: u64) {
        self.newest.store(request, Ordering::Relaxed);
    }

    pub fn search(&mut self, request: u64, query: String, store: &Store) {
        self.cancel(request);
        let revision = store.revisions();
        let snapshot = (self.revision != Some(revision))
            .then(|| (store.history().to_vec(), store.bookmarks().to_vec()));
        if self.sender.send((request, query, snapshot)).is_ok() {
            self.revision = Some(revision);
        }
    }
}
