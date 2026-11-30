//! ListenBrainz: the songs the user listens to, sent to their ListenBrainz profile, or a
//! server that works like it, once they connect an account and switch it on.
//!
//! Plays are followed here, on the main thread, as the player starts songs and plays or
//! pauses them; `mp_online::listenbrainz` decides when a play counts and sends it.

use std::cell::{Cell, OnceCell, Ref, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Instant;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use mp_core::util::unix_now;
use mp_core::{AppPaths, PlaybackState, PlayerEvent};
use mp_online::HttpClient;
use mp_online::listenbrainz::{Account, ListenBrainz, Plays, Status, TokenProblem};
use serde_json::Value;

use crate::context::AppContext;
use crate::player::Player;

mod imp {
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;

    use super::*;

    #[derive(Default)]
    pub struct ListenBrainzService {
        pub(super) http: OnceCell<Arc<dyn HttpClient>>,
        pub(super) queue_file: OnceCell<PathBuf>,
        /// The thread that sends listens, started when first needed.
        pub(super) sender: RefCell<Option<ListenBrainz>>,
        pub(super) plays: RefCell<Plays>,
        /// Goes off when the play under way counts as a listen.
        pub(super) timer: RefCell<Option<glib::SourceId>>,
        pub(super) status: Cell<Status>,
        pub(super) context: RefCell<Weak<AppContext>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ListenBrainzService {
        const NAME: &'static str = "MpListenBrainzService";
        type Type = super::ListenBrainzService;
    }

    impl ObjectImpl for ListenBrainzService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    /// Sends the songs the user listens to to ListenBrainz.
    pub struct ListenBrainzService(ObjectSubclass<imp::ListenBrainzService>);
}

impl ListenBrainzService {
    /// Listens go out through `http`.
    pub fn new(paths: &AppPaths, http: Arc<dyn HttpClient>) -> Self {
        let service: Self = glib::Object::new();
        let imp = service.imp();
        if imp.http.set(http).is_err() {
            unreachable!("a new service has no web client yet");
        }
        imp.queue_file
            .set(paths.listenbrainz_queue_file())
            .expect("a new service has no queue yet");
        service
    }

    /// Follows the player from now on, and sends listens if switched on.
    pub(crate) fn start(&self, ctx: &Rc<AppContext>) {
        self.imp().context.replace(Rc::downgrade(ctx));
        let service = self.downgrade();
        ctx.player.connect_track_started(move |player| {
            if let Some(service) = service.upgrade() {
                service.track_started(player);
            }
        });
        let service = self.downgrade();
        ctx.player.connect_player_event(move |event| {
            if let PlayerEvent::StateChanged(state) = event
                && let Some(service) = service.upgrade()
            {
                service.state_changed(*state);
            }
        });
        self.settings_changed();
    }

    /// Call after ListenBrainz' settings change: starts or stops sending.
    pub fn settings_changed(&self) {
        let Some(ctx) = self.context() else { return };
        let settings = ctx.settings().listenbrainz.clone();
        if settings.is_active() {
            self.sender().set_account(Some(Account {
                server: settings.server_url().to_owned(),
                token: settings.token,
            }));
        } else {
            if let Some(sender) = self.imp().sender.borrow().as_ref() {
                sender.set_account(None);
            }
            self.imp().plays.borrow_mut().clear();
            self.cancel_timer();
        }
        self.emit_changed();
    }

    /// How sending goes, as last heard.
    pub fn status(&self) -> Status {
        self.imp().status.get()
    }

    /// Checks `token` with the server at the API address `server`, away from the main
    /// thread, returning the account's name.
    pub async fn validate(&self, server: String, token: String) -> Result<String, TokenProblem> {
        let http = self.imp().http.get().expect("set when created").clone();
        gio::spawn_blocking(move || {
            mp_online::listenbrainz::validate_token(&*http, &server, &token)
        })
        .await
        .unwrap_or_else(|_| Err(TokenProblem::Unreachable("the check stopped".to_owned())))
    }

    /// Called when the account, the switch or how sending goes changes.
    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "changed",
            false,
            glib::closure_local!(move |service: &Self| f(service)),
        )
    }

    fn track_started(&self, player: &Player) {
        if !self.is_active() {
            return;
        }
        let Some(track) = player.current_track() else {
            return;
        };
        let playing = player.playback_state() == PlaybackState::Playing;
        let now_playing = self.imp().plays.borrow_mut().start(
            track.track().clone(),
            playing,
            Instant::now(),
            unix_now(),
        );
        self.send_now_playing(now_playing);
        self.schedule();
    }

    fn state_changed(&self, state: PlaybackState) {
        if !self.is_active() {
            return;
        }
        let now_playing = self.imp().plays.borrow_mut().set_playing(
            state == PlaybackState::Playing,
            Instant::now(),
            unix_now(),
        );
        self.send_now_playing(now_playing);
        self.schedule();
    }

    fn send_now_playing(&self, listen: Option<Value>) {
        if let Some(listen) = listen {
            self.sender().now_playing(listen);
        }
    }

    /// Sets the timer for when the play under way counts, if it's playing.
    fn schedule(&self) {
        self.cancel_timer();
        let Some(wait) = self.imp().plays.borrow().due_in(Instant::now()) else {
            return;
        };
        let service = self.downgrade();
        let timer = glib::timeout_add_local_once(wait, move || {
            if let Some(service) = service.upgrade() {
                service.imp().timer.take();
                service.count();
            }
        });
        self.imp().timer.replace(Some(timer));
    }

    fn cancel_timer(&self) {
        if let Some(timer) = self.imp().timer.take() {
            timer.remove();
        }
    }

    /// Sends the play under way as a listen, if it counts by now.
    fn count(&self) {
        let listen = self.imp().plays.borrow_mut().take_listen(Instant::now());
        match listen {
            Some(listen) => self.sender().listen(listen),
            None => self.schedule(),
        }
    }

    /// The sending thread, started on first use.
    fn sender(&self) -> Ref<'_, ListenBrainz> {
        let imp = self.imp();
        if imp.sender.borrow().is_none() {
            let http = imp.http.get().expect("set when created").clone();
            let queue_file = imp.queue_file.get().expect("set when created").clone();
            let (sender, statuses) = ListenBrainz::start(http, queue_file);
            imp.sender.replace(Some(sender));
            let service = self.downgrade();
            glib::spawn_future_local(async move {
                while let Ok(status) = statuses.recv().await {
                    let Some(service) = service.upgrade() else {
                        break;
                    };
                    service.status_changed(status);
                }
            });
        }
        Ref::map(imp.sender.borrow(), |sender| {
            sender.as_ref().expect("started above")
        })
    }

    fn status_changed(&self, status: Status) {
        let before = self.imp().status.replace(status);
        if status.refused
            && !before.refused
            && let Some(ctx) = self.context()
        {
            ctx.toast("ListenBrainz didn’t accept your token. Connect again in Preferences.");
        }
        self.emit_changed();
    }

    fn is_active(&self) -> bool {
        self.context()
            .is_some_and(|ctx| ctx.settings().listenbrainz.is_active())
    }

    fn emit_changed(&self) {
        self.emit_by_name::<()>("changed", &[]);
    }

    fn context(&self) -> Option<Rc<AppContext>> {
        self.imp().context.borrow().upgrade()
    }
}
