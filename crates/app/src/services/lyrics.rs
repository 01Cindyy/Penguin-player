//! Lyrics found online for Now Playing: by Online Lyrics, once it's switched on, and by
//! plugins that find lyrics. Both are asked at once, and the first lyrics found are the
//! answer, as when Online Lyrics was a plugin.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use mp_core::{AppPaths, LyricsSearch, OwnLyrics, Track};
use mp_online::{HttpClient, OnlineLyrics};

use crate::context::AppContext;

mod imp {
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;

    use super::*;

    #[derive(Default)]
    pub struct LyricsService {
        pub(super) online: OnceCell<Arc<OnlineLyrics>>,
        pub(super) context: RefCell<Weak<AppContext>>,
        /// The songs whose lyrics are looked up, as last told.
        pub(super) search: Cell<LyricsSearch>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LyricsService {
        const NAME: &'static str = "MpLyricsService";
        type Type = super::LyricsService;
    }

    impl ObjectImpl for LyricsService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    /// Finds lyrics online, through Online Lyrics and plugins.
    pub struct LyricsService(ObjectSubclass<imp::LyricsService>);
}

impl LyricsService {
    /// Online Lyrics searches through `http`.
    pub fn new(paths: &AppPaths, http: Arc<dyn HttpClient>) -> Self {
        let service: Self = glib::Object::new();
        let online = OnlineLyrics::new(http, paths.lyrics_not_found_file());
        if service.imp().online.set(Arc::new(online)).is_err() {
            unreachable!("a new service has no Online Lyrics yet");
        }
        service
    }

    /// Follows the plugins, once they have started.
    pub(crate) fn start(&self, ctx: &Rc<AppContext>) {
        self.imp().context.replace(Rc::downgrade(ctx));
        let service = self.downgrade();
        ctx.plugins.connect_changed(move |_| {
            if let Some(service) = service.upgrade() {
                service.update_search();
            }
        });
        self.update_search();
    }

    /// The songs whose lyrics are looked up online, by Online Lyrics or plugins.
    pub fn search(&self) -> LyricsSearch {
        self.imp().search.get()
    }

    /// Call when Online Lyrics' settings change.
    pub fn settings_changed(&self) {
        self.update_search();
    }

    /// Asks Online Lyrics and the plugins that look up songs with `own` lyrics for
    /// `track`'s: LRC or plain text, or `None` if they found none.
    pub async fn find(&self, track: Track, own: OwnLyrics) -> Option<String> {
        let ctx = self.context()?;
        let (sender, answers) = async_channel::bounded(2);
        let settings = ctx.settings().online_lyrics.clone();
        if settings.search().covers(own) {
            let online = self.online().clone();
            let track = track.clone();
            let sender = sender.clone();
            glib::spawn_future_local(async move {
                let found = gio::spawn_blocking(move || online.find(&track, own, &settings))
                    .await
                    .ok()
                    .flatten();
                let _ = sender.send(found).await;
            });
        }
        if ctx.plugins.lyrics_search().covers(own) {
            let plugins = ctx.plugins.clone();
            let sender = sender.clone();
            glib::spawn_future_local(async move {
                let _ = sender.send(plugins.find_lyrics(track, own).await).await;
            });
        }
        drop(sender);
        while let Ok(found) = answers.recv().await {
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Called when the songs whose lyrics are looked up change.
    pub fn connect_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "changed",
            false,
            glib::closure_local!(move |service: &Self| f(service)),
        )
    }

    fn update_search(&self) {
        let Some(ctx) = self.context() else { return };
        let online = ctx.settings().online_lyrics.search();
        let search = online.max(ctx.plugins.lyrics_search());
        if self.imp().search.replace(search) != search {
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    fn online(&self) -> &Arc<OnlineLyrics> {
        self.imp()
            .online
            .get()
            .expect("Online Lyrics is set when the service is created")
    }

    fn context(&self) -> Option<Rc<AppContext>> {
        self.imp().context.borrow().upgrade()
    }
}
