//! Background sync coordinator with `std::sync::mpsc` channels for CLI and TUI callers.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::api::client::XApiClient;
use crate::api::users::ApiUser;
use crate::error::{Error, Result, SyncError};
use crate::persistence::Database;

use super::engine::SyncEngine;
use super::incremental::resolve_sync_mode;
use super::types::SyncMode;

/// Commands sent to the background sync worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncCommand {
    /// Run sync; `force_full` maps to `resolve_sync_mode(..., true)`.
    Run { force_full: bool },
    /// Stop the worker thread after the current command finishes.
    Shutdown,
}

/// Events emitted by the background sync worker.
#[derive(Debug)]
pub enum SyncEvent {
    Started {
        mode: SyncMode,
    },
    Progress {
        pages_fetched: usize,
        tweets_new: usize,
    },
    Completed(super::types::SyncResult),
    Failed(Error),
}

/// Runs bookmark sync on a background thread and reports [`SyncEvent`] values over `mpsc`.
pub struct SyncCoordinator {
    command_tx: mpsc::Sender<SyncCommand>,
    event_rx: Option<mpsc::Receiver<SyncEvent>>,
    join_handle: Option<JoinHandle<()>>,
}

impl SyncCoordinator {
    /// Spawns a worker thread that owns the API client and locks `db` per page persist.
    #[must_use]
    pub fn start(db: Arc<Mutex<Database>>, client: XApiClient, user: ApiUser) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();

        let join_handle = thread::spawn(move || {
            worker_loop(&db, &client, &user, &command_rx, &event_tx);
        });

        Self {
            command_tx,
            event_rx: Some(event_rx),
            join_handle: Some(join_handle),
        }
    }

    /// Returns a clone of the command sender for other threads.
    #[must_use]
    pub fn command_sender(&self) -> mpsc::Sender<SyncCommand> {
        self.command_tx.clone()
    }

    /// Takes ownership of the event receiver (typically once, by the UI or test harness).
    ///
    /// # Panics
    ///
    /// Panics when the receiver has already been taken.
    pub fn take_event_receiver(&mut self) -> mpsc::Receiver<SyncEvent> {
        self.event_rx
            .take()
            .expect("sync event receiver already taken")
    }

    /// Sends [`SyncCommand::Shutdown`] and joins the worker thread (blocking).
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Other`] when the worker thread panicked.
    pub fn shutdown(mut self) -> Result<()> {
        let _ = self.command_tx.send(SyncCommand::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            handle.join().map_err(|_| {
                Error::Sync(SyncError::Other(
                    "sync coordinator worker thread panicked".to_string(),
                ))
            })?;
        }
        Ok(())
    }
}

fn worker_loop(
    db: &Arc<Mutex<Database>>,
    client: &XApiClient,
    user: &ApiUser,
    command_rx: &mpsc::Receiver<SyncCommand>,
    event_tx: &mpsc::Sender<SyncEvent>,
) {
    while let Ok(command) = command_rx.recv() {
        match command {
            SyncCommand::Run { force_full } => {
                log::info!("sync coordinator: Run received (force_full={force_full})");
                if let Err(err) = run_sync_job(db, client, user, force_full, event_tx) {
                    let _ = event_tx.send(SyncEvent::Failed(err));
                }
            }
            SyncCommand::Shutdown => {
                log::info!("sync coordinator: Shutdown received");
                break;
            }
        }
    }
}

fn run_sync_job(
    db_arc: &Arc<Mutex<Database>>,
    client: &XApiClient,
    user: &ApiUser,
    force_full: bool,
    event_tx: &mpsc::Sender<SyncEvent>,
) -> Result<()> {
    let mode = {
        let db = db_arc
            .lock()
            .map_err(|_| SyncError::Other("database mutex poisoned".to_string()))?;
        resolve_sync_mode(&db, force_full)?
    };

    send_event(event_tx, SyncEvent::Started { mode })?;

    let mut progress = |pages_fetched: usize, tweets_new: usize| {
        let _ = event_tx.send(SyncEvent::Progress {
            pages_fetched,
            tweets_new,
        });
    };

    let result = SyncEngine::run_with_shared_db(db_arc, client, user, mode, Some(&mut progress))?;
    send_event(event_tx, SyncEvent::Completed(result))?;
    Ok(())
}

fn send_event(event_tx: &mpsc::Sender<SyncEvent>, event: SyncEvent) -> Result<()> {
    event_tx
        .send(event)
        .map_err(|_| SyncError::Other("sync event receiver dropped".to_string()).into())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tiny_http::{Response as HttpResponse, StatusCode as HttpStatusCode};

    use super::*;
    use crate::api::test_support::{
        json_content_type_header, mock_api_server, sample_access_token,
    };
    use crate::persistence::{
        KEY_AUTHENTICATED_USER_ID, KEY_LAST_SYNC_AT, KEY_LAST_SYNC_PAGINATION_TOKEN,
    };
    use crate::persistence::{count_bookmarks, get_bookmark, get_sync_value, open_test_db};

    const USER_ID: &str = "1234567890123456789";

    const PAGE_ONE_WITH_NEXT_TOKEN_JSON: &str = r#"{
  "data": [
    {
      "id": "page1-tweet",
      "text": "Page one tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1,
    "next_token": "page2token"
  }
}"#;

    const PAGE_TWO_FINAL_JSON: &str = r#"{
  "data": [
    {
      "id": "page2-tweet",
      "text": "Page two tweet",
      "author_id": "1234567890123456789"
    }
  ],
  "meta": {
    "result_count": 1
  }
}"#;

    fn sample_api_user() -> ApiUser {
        ApiUser {
            id: USER_ID.to_string(),
            username: "example_user".to_string(),
            name: "Example User".to_string(),
            profile_image_url: None,
        }
    }

    fn two_page_full_sync_mock() -> (crate::api::test_support::MockApiServer, Arc<AtomicUsize>) {
        let request_count = Arc::new(AtomicUsize::new(0));
        let request_count_for_handler = Arc::clone(&request_count);

        let mock = mock_api_server(move |request| {
            let url = request.url();
            let call = request_count_for_handler.fetch_add(1, Ordering::SeqCst);

            let body = match call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    assert!(url.contains("page2token"));
                    PAGE_TWO_FINAL_JSON
                }
                other => panic!("unexpected extra request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });

        (mock, request_count)
    }

    #[test]
    fn run_command_emits_started_progress_and_completed() {
        let (_dir, db) = open_test_db();
        let db = Arc::new(Mutex::new(db));
        let db_for_check = Arc::clone(&db);
        let (mock, request_count) = two_page_full_sync_mock();
        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());

        let mut coordinator = SyncCoordinator::start(db, client, sample_api_user());
        let event_rx = coordinator.take_event_receiver();
        let command_tx = coordinator.command_sender();

        command_tx
            .send(SyncCommand::Run { force_full: true })
            .expect("send run command");

        assert!(matches!(
            event_rx.recv().expect("started event"),
            SyncEvent::Started {
                mode: SyncMode::Full
            }
        ));

        assert!(matches!(
            event_rx.recv().expect("progress page 1"),
            SyncEvent::Progress {
                pages_fetched: 1,
                tweets_new: 1,
            }
        ));

        assert!(matches!(
            event_rx.recv().expect("progress page 2"),
            SyncEvent::Progress {
                pages_fetched: 2,
                tweets_new: 2,
            }
        ));

        let completed = event_rx.recv().expect("completed event");
        match completed {
            SyncEvent::Completed(result) => {
                assert_eq!(result.mode, SyncMode::Full);
                assert_eq!(result.pages_fetched, 2);
                assert_eq!(result.tweets_upserted, 2);
                assert_eq!(result.tweets_new, 2);
                assert!(!result.stopped_early);
                assert!(result.completed);
            }
            other => panic!("expected Completed, got {other:?}"),
        }

        assert_eq!(request_count.load(Ordering::SeqCst), 2);

        let locked_db = db_for_check.lock().expect("lock database");
        assert_eq!(count_bookmarks(&locked_db).expect("count bookmarks"), 2);
        assert!(
            get_bookmark(&locked_db, "page1-tweet")
                .expect("get page1")
                .is_some()
        );
        assert!(
            get_bookmark(&locked_db, "page2-tweet")
                .expect("get page2")
                .is_some()
        );
        assert_eq!(
            get_sync_value(&locked_db, KEY_LAST_SYNC_PAGINATION_TOKEN).expect("get token"),
            None
        );
        assert!(
            get_sync_value(&locked_db, KEY_LAST_SYNC_AT)
                .expect("get last sync at")
                .is_some()
        );
        assert_eq!(
            get_sync_value(&locked_db, KEY_AUTHENTICATED_USER_ID).expect("get user id"),
            Some(USER_ID.to_string())
        );
        drop(locked_db);

        coordinator.shutdown().expect("shutdown coordinator");
    }

    #[test]
    fn failed_sync_emits_failed_then_accepts_another_run() {
        let (_dir, db) = open_test_db();
        let db = Arc::new(Mutex::new(db));

        let run_count = Arc::new(AtomicUsize::new(0));
        let run_count_for_handler = Arc::clone(&run_count);

        let mock = mock_api_server(move |request| {
            let run = run_count_for_handler.fetch_add(1, Ordering::SeqCst);
            if run == 0 {
                let response = HttpResponse::from_string(r#"{"title":"Unauthorized"}"#)
                    .with_status_code(HttpStatusCode(401));
                request.respond(response).expect("respond unauthorized");
                return;
            }

            let url = request.url();
            let page_call = run - 1;
            let body = match page_call {
                0 => {
                    assert!(!url.contains("pagination_token="));
                    PAGE_ONE_WITH_NEXT_TOKEN_JSON
                }
                1 => {
                    assert!(url.contains("pagination_token="));
                    PAGE_TWO_FINAL_JSON
                }
                other => panic!("unexpected request #{other}"),
            };

            let response = HttpResponse::from_string(body)
                .with_status_code(HttpStatusCode(200))
                .with_header(json_content_type_header());
            request.respond(response).expect("respond to mock request");
        });
        let client = XApiClient::with_base_url(sample_access_token(), mock.base_url());

        let mut coordinator = SyncCoordinator::start(db, client, sample_api_user());
        let event_rx = coordinator.take_event_receiver();
        let command_tx = coordinator.command_sender();

        command_tx
            .send(SyncCommand::Run { force_full: true })
            .expect("send failing run");

        assert!(matches!(
            event_rx.recv().expect("started event"),
            SyncEvent::Started { .. }
        ));
        assert!(matches!(
            event_rx.recv().expect("failed event"),
            SyncEvent::Failed(_)
        ));

        command_tx
            .send(SyncCommand::Run { force_full: true })
            .expect("send successful run");

        assert!(matches!(
            event_rx.recv().expect("started"),
            SyncEvent::Started { .. }
        ));
        assert!(matches!(
            event_rx.recv().expect("progress 1"),
            SyncEvent::Progress { .. }
        ));
        assert!(matches!(
            event_rx.recv().expect("progress 2"),
            SyncEvent::Progress { .. }
        ));
        match event_rx.recv().expect("completed") {
            SyncEvent::Completed(result) => {
                assert_eq!(result.pages_fetched, 2);
                assert_eq!(result.tweets_new, 2);
                assert!(result.completed);
            }
            other => panic!("expected Completed, got {other:?}"),
        }

        assert_eq!(run_count.load(Ordering::SeqCst), 3);
        coordinator.shutdown().expect("shutdown coordinator");
    }

    #[test]
    fn shutdown_joins_worker_without_hanging() {
        let (_dir, db) = open_test_db();
        let db = Arc::new(Mutex::new(db));
        let client = XApiClient::with_base_url(sample_access_token(), "http://127.0.0.1:1");

        let coordinator = SyncCoordinator::start(db, client, sample_api_user());
        coordinator.shutdown().expect("shutdown idle coordinator");
    }
}
