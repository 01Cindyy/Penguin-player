//! Discord Status: the playing song on the user's Discord profile, once it's switched
//! on, while Discord is open on this computer.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::glib;
use mp_core::PlayerEvent;
use mp_core::app_info::DISCORD_APPLICATION_ID;
use mp_online::{DiscordConfig, DiscordPresence, status_activity};

use crate::context::AppContext;

/// Shows what's playing on Discord. Nothing reaches Discord until it's switched on.
pub struct DiscordStatus {
    presence: DiscordPresence,
    context: RefCell<Weak<AppContext>>,
    /// Whether an update waits for the player to finish what it's doing.
    pending: Cell<bool>,
}

impl DiscordStatus {
    pub fn new() -> Self {
        Self {
            presence: DiscordPresence::new(DiscordConfig::new(DISCORD_APPLICATION_ID)),
            context: RefCell::default(),
            pending: Cell::new(false),
        }
    }

    /// Follows the player from now on.
    pub(crate) fn start(&self, ctx: &Rc<AppContext>) {
        self.context.replace(Rc::downgrade(ctx));
        let weak = Rc::downgrade(ctx);
        ctx.player.connect_player_event(move |event| {
            if let Some(ctx) = weak.upgrade()
                && matches!(
                    event,
                    PlayerEvent::TrackChanged(_)
                        | PlayerEvent::StateChanged(_)
                        | PlayerEvent::Seeked { .. }
                )
            {
                ctx.discord.update();
            }
        });
        self.update();
    }

    /// Shows the player's state as it is once the main loop is idle, by when the
    /// player has finished the change it told of (a new song's position is set after
    /// the song). Call after changing Discord Status' settings, too.
    pub fn update(&self) {
        if self.pending.replace(true) {
            return;
        }
        let weak = self.context.borrow().clone();
        glib::idle_add_local_once(move || {
            if let Some(ctx) = weak.upgrade() {
                ctx.discord.pending.set(false);
                ctx.discord.show(&ctx);
            }
        });
    }

    /// Takes the song off Discord, as the app quits.
    pub(crate) fn shutdown(&self) {
        self.presence.set(None);
    }

    fn show(&self, ctx: &AppContext) {
        let settings = ctx.settings().discord_status.clone();
        let activity = settings
            .enabled
            .then(|| {
                let track = ctx.player.current_track();
                status_activity(
                    track.as_ref().map(|track| track.track()),
                    ctx.player.playback_state(),
                    Duration::from_millis(ctx.player.position()),
                    &settings,
                )
            })
            .flatten();
        self.presence.set(activity);
    }
}
