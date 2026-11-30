//! Sends listens on a thread of its own, at most one request a second as ListenBrainz
//! asks, keeping those it can't send yet and trying again later.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::queue::Queue;
use crate::http::{HttpClient, HttpResponse};

/// Most listens ListenBrainz takes in one request.
const MAX_LISTENS_PER_REQUEST: usize = 1000;
/// Longest error message from the server kept for the log.
const MAX_LOGGED_CHARS: usize = 300;

const TIMING: Timing = Timing {
    min_interval: Duration::from_secs(1),
    first_retry: Duration::from_secs(30),
    max_retry: Duration::from_secs(15 * 60),
};

struct Timing {
    /// Least time between two requests.
    min_interval: Duration,
    /// How long to wait after the server couldn't be reached, doubling each time it
    /// still can't up to `max_retry`.
    first_retry: Duration,
    max_retry: Duration,
}

/// Where listens go, and the token they go with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The API address, such as `https://api.listenbrainz.org`.
    pub server: String,
    pub token: String,
}

/// How sending goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    /// Listens not sent yet.
    pub waiting: usize,
    /// The server refused the token, so nothing is sent until another account is set.
    pub refused: bool,
}

enum Message {
    Account(Option<Account>),
    NowPlaying(Value),
    Listen(Value),
}

/// The handle to the sending thread. Listens still waiting when it's dropped are kept
/// for the next run.
pub struct ListenBrainz {
    messages: mpsc::Sender<Message>,
}

impl ListenBrainz {
    /// Starts the thread, which sends through `http` and keeps listens waiting in
    /// `queue_file`. The receiver hears how sending goes.
    pub fn start(
        http: Arc<dyn HttpClient>,
        queue_file: PathBuf,
    ) -> (Self, async_channel::Receiver<Status>) {
        let (messages, inbox) = mpsc::channel();
        let (status, statuses) = async_channel::unbounded();
        let spawned = std::thread::Builder::new()
            .name("listenbrainz".to_owned())
            .spawn(move || Worker::new(http, queue_file, TIMING, status).run(&inbox));
        if let Err(err) = spawned {
            log::error!("Could not start the ListenBrainz thread: {err}");
        }
        (Self { messages }, statuses)
    }

    /// Sends listens with `account` from now on, or none for `None`.
    pub fn set_account(&self, account: Option<Account>) {
        self.send(Message::Account(account));
    }

    /// Shows `listen` as playing now. It's not kept if it can't be sent.
    pub fn now_playing(&self, listen: Value) {
        self.send(Message::NowPlaying(listen));
    }

    /// Sends `listen`, now or once the server can be reached.
    pub fn listen(&self, listen: Value) {
        self.send(Message::Listen(listen));
    }

    fn send(&self, message: Message) {
        // Only fails once the thread is gone, and then nobody can send.
        let _ = self.messages.send(message);
    }
}

/// What the server said to a request.
#[derive(Debug, PartialEq)]
enum Answer {
    Accepted,
    /// The listens are invalid, for the reason given.
    Refused(String),
    /// The token is wrong.
    Unauthorized,
    /// Too many requests: wait as long as the server says, if it does.
    Busy(Option<Duration>),
    /// No answer, or a server error.
    Failed,
}

struct Worker {
    http: Arc<dyn HttpClient>,
    queue: Queue,
    timing: Timing,
    account: Option<Account>,
    refused: bool,
    /// When to try sending again; `None` to send as soon as there's something to send.
    retry_at: Option<Instant>,
    retry_delay: Duration,
    /// After the server refused a batch of listens, they go one by one, to find the
    /// one it refuses.
    one_by_one: bool,
    last_request: Option<Instant>,
    statuses: async_channel::Sender<Status>,
    told: Option<Status>,
}

impl Worker {
    fn new(
        http: Arc<dyn HttpClient>,
        queue_file: PathBuf,
        timing: Timing,
        statuses: async_channel::Sender<Status>,
    ) -> Self {
        Self {
            http,
            queue: Queue::load(queue_file),
            retry_delay: timing.first_retry,
            timing,
            account: None,
            refused: false,
            retry_at: None,
            one_by_one: false,
            last_request: None,
            statuses,
            told: None,
        }
    }

    fn run(mut self, inbox: &mpsc::Receiver<Message>) {
        loop {
            self.report();
            let message = match self.wait() {
                Some(wait) => inbox.recv_timeout(wait),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match message {
                Ok(message) => self.handle(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.send_if_due();
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Account(account) => {
                self.account = account;
                self.refused = false;
                self.retry_at = None;
                self.retry_delay = self.timing.first_retry;
            }
            Message::NowPlaying(listen) => {
                if self.account.is_none() || self.refused {
                    return;
                }
                match self.submit("playing_now", &[listen]) {
                    // The server can be reached again, so what waits can go now.
                    Answer::Accepted => self.retry_at = None,
                    Answer::Unauthorized => self.refused = true,
                    Answer::Busy(after) => self.retry_later(after),
                    Answer::Refused(_) | Answer::Failed => {}
                }
            }
            Message::Listen(listen) => self.queue.push(listen),
        }
    }

    /// How long until the listens waiting are due, or `None` while none can be sent.
    fn wait(&self) -> Option<Duration> {
        if self.account.is_none() || self.refused || self.queue.is_empty() {
            return None;
        }
        let now = Instant::now();
        Some(
            self.retry_at
                .map_or(Duration::ZERO, |at| at.saturating_duration_since(now)),
        )
    }

    /// Sends the oldest listens waiting, if they're due.
    fn send_if_due(&mut self) {
        if self.wait() != Some(Duration::ZERO) {
            return;
        }
        let count = if self.one_by_one {
            1
        } else {
            self.queue.len().min(MAX_LISTENS_PER_REQUEST)
        };
        let kind = if count == 1 { "single" } else { "import" };
        let listens = self.queue.first(count).to_vec();
        match self.submit(kind, &listens) {
            Answer::Accepted => {
                self.queue.remove_first(count);
                self.retry_at = None;
                self.retry_delay = self.timing.first_retry;
                if self.queue.is_empty() {
                    self.one_by_one = false;
                }
            }
            Answer::Refused(why) if count > 1 => {
                log::info!(
                    "ListenBrainz refused {count} listens, so sending them one by one: {why}"
                );
                self.one_by_one = true;
            }
            Answer::Refused(why) => {
                log::warn!("ListenBrainz refused a listen, which is dropped: {why}");
                self.queue.remove_first(1);
                self.one_by_one = false;
            }
            Answer::Unauthorized => self.refused = true,
            Answer::Busy(after) => self.retry_later(after),
            Answer::Failed => self.retry_later(None),
        }
    }

    /// Waits `after`, as the server asked, or longer each time it can't be reached.
    fn retry_later(&mut self, after: Option<Duration>) {
        let delay = after.unwrap_or(self.retry_delay);
        self.retry_at = Some(Instant::now() + delay);
        if after.is_none() {
            self.retry_delay = (self.retry_delay * 2).min(self.timing.max_retry);
        }
    }

    fn submit(&mut self, kind: &str, listens: &[Value]) -> Answer {
        let Some(account) = &self.account else {
            return Answer::Failed;
        };
        let request = super::authorized(&account.server, &account.token, "submit-listens");
        let body = json!({ "listen_type": kind, "payload": listens }).to_string();
        self.pace();
        match self.http.post_json(&request, body.as_bytes()) {
            Ok(response) if response.is_ok() => Answer::Accepted,
            Ok(response) => match response.status {
                400 => Answer::Refused(error_message(&response)),
                401 => Answer::Unauthorized,
                429 => Answer::Busy(response.retry_after),
                status => {
                    log::info!("ListenBrainz answered with status {status}");
                    Answer::Failed
                }
            },
            Err(err) => {
                log::info!("Could not reach ListenBrainz: {err}");
                Answer::Failed
            }
        }
    }

    /// Waits until a second has passed since the last request.
    fn pace(&mut self) {
        if let Some(last) = self.last_request {
            let wait = (last + self.timing.min_interval).saturating_duration_since(Instant::now());
            std::thread::sleep(wait);
        }
        self.last_request = Some(Instant::now());
    }

    fn report(&mut self) {
        let status = Status {
            waiting: self.queue.len(),
            refused: self.refused,
        };
        if self.told != Some(status) {
            self.told = Some(status);
            let _ = self.statuses.try_send(status);
        }
    }
}

/// The reason in an error response: its `error` field, or its text.
fn error_message(response: &HttpResponse) -> String {
    let answer: Option<Value> = serde_json::from_slice(&response.body).ok();
    let message = answer
        .as_ref()
        .and_then(|answer| answer["error"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| String::from_utf8_lossy(&response.body).into_owned());
    message.chars().take(MAX_LOGGED_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;
    use crate::http::HttpRequest;

    /// How the stand-in answers a request with a body.
    type Reply = dyn Fn(&str) -> Result<HttpResponse, String> + Send + Sync;

    /// A stand-in for ListenBrainz: answers with `answer` and keeps every request.
    struct FakeServer {
        answer: Box<Reply>,
        requests: Mutex<VecDeque<(HttpRequest, Value)>>,
    }

    impl HttpClient for FakeServer {
        fn get(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
            Err("not expected".into())
        }

        fn post_json(&self, request: &HttpRequest, body: &[u8]) -> Result<HttpResponse, String> {
            let body = String::from_utf8(body.to_vec()).unwrap();
            let answer = (self.answer)(&body);
            let json = serde_json::from_str(&body).unwrap();
            self.requests
                .lock()
                .unwrap()
                .push_back((request.clone(), json));
            answer
        }
    }

    impl FakeServer {
        /// The listen type and listens of the next request.
        fn next(&self) -> (String, Vec<Value>) {
            let (_, body) = self
                .requests
                .lock()
                .unwrap()
                .pop_front()
                .expect("a request");
            (
                body["listen_type"].as_str().unwrap().to_owned(),
                body["payload"].as_array().unwrap().clone(),
            )
        }

        fn is_done(&self) -> bool {
            self.requests.lock().unwrap().is_empty()
        }
    }

    fn status(code: u16) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            status: code,
            body: br#"{ "code": 400, "error": "bad listen" }"#.to_vec(),
            retry_after: (code == 429).then_some(Duration::from_secs(7)),
        })
    }

    struct Test {
        server: Arc<FakeServer>,
        worker: Worker,
        statuses: async_channel::Receiver<Status>,
        _dir: tempfile::TempDir,
    }

    impl Test {
        fn new(
            answer: impl Fn(&str) -> Result<HttpResponse, String> + Send + Sync + 'static,
        ) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let server = Arc::new(FakeServer {
                answer: Box::new(answer),
                requests: Mutex::default(),
            });
            let timing = Timing {
                min_interval: Duration::ZERO,
                first_retry: Duration::from_secs(30),
                max_retry: Duration::from_secs(60),
            };
            let (sender, statuses) = async_channel::unbounded();
            let mut worker = Worker::new(
                server.clone(),
                dir.path().join("queue.json"),
                timing,
                sender,
            );
            worker.handle(Message::Account(Some(account())));
            Self {
                server,
                worker,
                statuses,
                _dir: dir,
            }
        }

        fn listen(&mut self, at: i64) {
            self.worker
                .handle(Message::Listen(json!({ "listened_at": at })));
            self.worker.send_if_due();
        }

        /// Lets the time to try again pass.
        fn later(&mut self) {
            self.worker.retry_at = None;
            self.worker.send_if_due();
        }

        /// The status as last reported.
        fn status(&mut self) -> Status {
            self.worker.report();
            self.worker.told.unwrap()
        }
    }

    fn account() -> Account {
        Account {
            server: "https://api.listenbrainz.org".into(),
            token: "secret".into(),
        }
    }

    #[test]
    fn listens_go_with_the_token() {
        let mut test = Test::new(|_| status(200));
        test.listen(1);
        let (request, body) = test.server.requests.lock().unwrap().pop_front().unwrap();
        assert_eq!(request.url, "https://api.listenbrainz.org/1/submit-listens");
        assert_eq!(
            request.headers,
            [("Authorization".to_owned(), "Token secret".to_owned())]
        );
        assert_eq!(
            body,
            json!({ "listen_type": "single", "payload": [{ "listened_at": 1 }] })
        );
        assert_eq!(test.status(), Status::default());
        assert_eq!(test.statuses.try_recv(), Ok(Status::default()));
    }

    #[test]
    fn listens_wait_while_the_server_cant_be_reached() {
        let reachable = Arc::new(Mutex::new(false));
        let up = reachable.clone();
        let mut test = Test::new(move |_| {
            if *up.lock().unwrap() {
                status(200)
            } else {
                Err("offline".into())
            }
        });
        test.listen(1);
        test.listen(2);
        assert_eq!(test.server.next().1.len(), 1);
        assert!(test.server.is_done(), "the second waits its turn");
        assert_eq!(test.status().waiting, 2);
        assert_eq!(test.worker.retry_delay, Duration::from_secs(60));

        // Playing now goes at once, and isn't kept.
        test.worker.handle(Message::NowPlaying(json!({})));
        assert_eq!(test.server.next().0, "playing_now");
        assert_eq!(test.status().waiting, 2);

        *reachable.lock().unwrap() = true;
        test.later();
        assert_eq!(
            test.server.next(),
            (
                "import".to_owned(),
                vec![json!({ "listened_at": 1 }), json!({ "listened_at": 2 })]
            )
        );
        assert_eq!(test.status().waiting, 0);
    }

    #[test]
    fn a_refused_token_stops_sending_until_another_account_is_set() {
        let mut test = Test::new(|_| status(401));
        test.listen(1);
        test.server.next();
        assert_eq!(
            test.status(),
            Status {
                waiting: 1,
                refused: true
            }
        );
        assert_eq!(test.worker.wait(), None);
        test.worker.handle(Message::NowPlaying(json!({})));
        assert!(test.server.is_done(), "nothing goes with a refused token");

        test.worker.handle(Message::Account(Some(account())));
        assert!(!test.status().refused);
        assert_eq!(test.worker.wait(), Some(Duration::ZERO));
    }

    #[test]
    fn a_listen_the_server_refuses_is_found_and_dropped() {
        let mut test = Test::new(|body| {
            if body.contains("\"bad\"") {
                status(400)
            } else {
                status(200)
            }
        });
        test.worker.account = None;
        for listen in [json!("good"), json!("bad"), json!("fine")] {
            test.worker.handle(Message::Listen(listen));
        }
        test.worker.handle(Message::Account(Some(account())));
        for _ in 0..4 {
            test.worker.send_if_due();
        }
        let sent: Vec<(String, Vec<Value>)> =
            std::iter::from_fn(|| (!test.server.is_done()).then(|| test.server.next())).collect();
        let expected = [
            ("import", vec![json!("good"), json!("bad"), json!("fine")]),
            ("single", vec![json!("good")]),
            ("single", vec![json!("bad")]),
            ("single", vec![json!("fine")]),
        ]
        .map(|(kind, listens)| (kind.to_owned(), listens));
        assert_eq!(sent, expected);
        assert_eq!(test.status().waiting, 0);
    }

    #[test]
    fn a_busy_server_is_given_the_time_it_asks_for() {
        let mut test = Test::new(|_| status(429));
        test.listen(1);
        let wait = test.worker.wait().unwrap();
        assert!(
            wait > Duration::from_secs(6) && wait <= Duration::from_secs(7),
            "{wait:?}"
        );
        assert_eq!(
            test.worker.retry_delay,
            Duration::from_secs(30),
            "not counted as down"
        );
    }

    #[test]
    fn nothing_is_sent_without_an_account() {
        let mut test = Test::new(|_| status(200));
        test.worker.handle(Message::Account(None));
        test.listen(1);
        test.worker.handle(Message::NowPlaying(json!({})));
        assert!(test.server.is_done());
        assert_eq!(test.status().waiting, 1);
    }
}
