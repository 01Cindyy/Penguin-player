//! The Online group on the General page: Online Lyrics, Discord Status and ListenBrainz
//! (in `listenbrainz.rs`), each with a switch and its settings on a page of its own. All
//! stay off until switched on.

use std::rc::Rc;

use adw::prelude::*;
use mp_core::{
    APP_NAME, DiscordStatusSettings, DiscordStatusText, OnlineLyricsSettings, PreferOnlineLyrics,
};

use crate::context::AppContext;

const LYRICS: &str = "Online Lyrics";
const LYRICS_DESCRIPTION: &str = "Finds lyrics on LRCLIB for songs that have none of their \
                                  own, or better ones if you prefer, when you open them in \
                                  Now Playing.";
const LYRICS_PRIVACY: &str = "Only the title, artist and album of songs are sent, and only \
                              when you open their lyrics. Unless you prefer online lyrics, \
                              that’s only for songs without lyrics of their own.";
const LYRICS_SITE: &str = "lrclib.net";

const DISCORD: &str = "Discord Status";
const DISCORD_DESCRIPTION: &str = "Shows what you’re listening to on your Discord profile \
                                   while Discord is open on this computer.";
const DISCORD_PRIVACY: &str = "Discord shows the details you choose in these settings to \
                               people who can see your profile, while Discord is open on \
                               this computer.";

const PREFER: [(PreferOnlineLyrics, &str); 3] = [
    (PreferOnlineLyrics::Never, "Never"),
    (PreferOnlineLyrics::Untimed, "Over Untimed Lyrics"),
    (PreferOnlineLyrics::Always, "Always"),
];

const STATUS: [(DiscordStatusText, &str); 3] = [
    (DiscordStatusText::Name, APP_NAME),
    (DiscordStatusText::Artist, "Artist"),
    (DiscordStatusText::Title, "Song Title"),
];

pub(super) fn group(ctx: &Rc<AppContext>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Online")
        .description("Opt in online features for penguin player.")
        .build();
    let weak = Rc::downgrade(ctx);
    let (lyrics, _) = feature_row(
        LYRICS,
        &format!("{LYRICS_DESCRIPTION}\nConnects to {LYRICS_SITE}"),
        ctx.settings().online_lyrics.enabled,
        lyrics_setting(ctx, |settings, on| settings.enabled = on),
        move || weak.upgrade().map(|ctx| lyrics_page(&ctx)),
    );
    group.add(&lyrics);
    let weak = Rc::downgrade(ctx);
    let (discord, _) = feature_row(
        DISCORD,
        &format!("{DISCORD_DESCRIPTION}\nUses Discord"),
        ctx.settings().discord_status.enabled,
        discord_setting(ctx, |settings, on| settings.enabled = on),
        move || weak.upgrade().map(|ctx| discord_page(&ctx)),
    );
    group.add(&discord);
    group.add(&super::listenbrainz::row(ctx));
    group
}

/// A row with a switch, and a button that opens the page `settings` makes.
pub(super) fn feature_row(
    title: &str,
    subtitle: &str,
    active: bool,
    switched: impl Fn(bool) + 'static,
    settings: impl Fn() -> Option<adw::NavigationPage> + 'static,
) -> (adw::ActionRow, gtk::Switch) {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build();
    let switch = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .active(active)
        .build();
    switch.update_property(&[gtk::accessible::Property::Label(&format!("Use {title}"))]);
    switch.connect_active_notify(move |switch| switched(switch.is_active()));
    row.add_suffix(&super::subpage_button(
        &format!("{title} Settings"),
        settings,
    ));
    row.add_suffix(&switch);
    row.set_activatable_widget(Some(&switch));
    (row, switch)
}

fn lyrics_page(ctx: &Rc<AppContext>) -> adw::NavigationPage {
    let current = ctx.settings().online_lyrics.clone();
    let settings = adw::PreferencesGroup::builder()
        .description(LYRICS_DESCRIPTION)
        .build();
    settings.add(&choice_row(
        "Prefer Online Lyrics",
        "Over songs’ own lyrics. Timed lyrics always win over untimed ones.",
        &PREFER,
        current.prefer,
        lyrics_setting(ctx, |settings, prefer| settings.prefer = prefer),
    ));
    settings.add(&switch_row(
        "Lyrics Without Timing",
        "Show plain lyrics when no timed ones are found",
        current.plain,
        lyrics_setting(ctx, |settings, on| settings.plain = on),
    ));
    let weak = Rc::downgrade(ctx);
    settings.add(&switch_row(
        "Save Next to Songs",
        "Keep lyrics found online as .lrc files beside the songs, where other players can \
         use them too. Otherwise, or where a song has one already, they’re kept in the \
         app’s cache.",
        ctx.settings().save_found_lyrics,
        move |on| {
            if let Some(ctx) = weak.upgrade() {
                ctx.update_settings(|settings| settings.save_found_lyrics = on);
            }
        },
    ));
    let access = super::access_group(LYRICS_PRIVACY, &[(LYRICS_SITE, super::SITE_ACCESS)]);
    super::subpage(LYRICS, &[settings, access])
}

fn discord_page(ctx: &Rc<AppContext>) -> adw::NavigationPage {
    let current = ctx.settings().discord_status.clone();
    let settings = adw::PreferencesGroup::builder()
        .description(DISCORD_DESCRIPTION)
        .build();
    let switches: [(&str, &str, bool, DiscordSwitch); 5] = [
        ("Song Title", "", current.title, |settings, on| {
            settings.title = on
        }),
        ("Artist", "", current.artist, |settings, on| {
            settings.artist = on
        }),
        (
            "Album",
            "Shown when pointing at the picture",
            current.album,
            |settings, on| settings.album = on,
        ),
        (
            "Progress",
            "How far into the song you are",
            current.progress,
            |settings, on| settings.progress = on,
        ),
        (
            "Paused Songs",
            "Keep showing a song while it’s paused",
            current.paused,
            |settings, on| settings.paused = on,
        ),
    ];
    for (title, subtitle, active, change) in switches {
        settings.add(&switch_row(
            title,
            subtitle,
            active,
            discord_setting(ctx, change),
        ));
    }
    settings.add(&choice_row(
        "Status",
        "What member lists show after “Listening to”",
        &STATUS,
        current.status,
        discord_setting(ctx, |settings, status| settings.status = status),
    ));
    let access = super::access_group(
        DISCORD_PRIVACY,
        &[(
            "Discord",
            "Can show what you’re listening to on your profile",
        )],
    );
    super::subpage(DISCORD, &[settings, access])
}

/// Turns one of Discord Status' details on or off.
type DiscordSwitch = fn(&mut DiscordStatusSettings, bool);

/// A handler that changes Online Lyrics' settings with `change`.
fn lyrics_setting<T: 'static>(
    ctx: &Rc<AppContext>,
    change: fn(&mut OnlineLyricsSettings, T),
) -> impl Fn(T) + 'static {
    let ctx = Rc::downgrade(ctx);
    move |value| {
        if let Some(ctx) = ctx.upgrade() {
            ctx.update_settings(|settings| change(&mut settings.online_lyrics, value));
            ctx.lyrics.settings_changed();
        }
    }
}

/// A handler that changes Discord Status' settings with `change`.
fn discord_setting<T: 'static>(
    ctx: &Rc<AppContext>,
    change: fn(&mut DiscordStatusSettings, T),
) -> impl Fn(T) + 'static {
    let ctx = Rc::downgrade(ctx);
    move |value| {
        if let Some(ctx) = ctx.upgrade() {
            ctx.update_settings(|settings| change(&mut settings.discord_status, value));
            ctx.discord.update();
        }
    }
}

fn switch_row(
    title: &str,
    subtitle: &str,
    active: bool,
    changed: impl Fn(bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .active(active)
        .build();
    row.connect_active_notify(move |row| changed(row.is_active()));
    row
}

/// A row to pick one of `choices`, each a value and its name.
fn choice_row<T: Copy + PartialEq + 'static>(
    title: &str,
    subtitle: &str,
    choices: &'static [(T, &'static str)],
    current: T,
    changed: impl Fn(T) + 'static,
) -> adw::ComboRow {
    let names: Vec<&str> = choices.iter().map(|(_, name)| *name).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .subtitle(subtitle)
        .model(&gtk::StringList::new(&names))
        .build();
    let selected = choices.iter().position(|(value, _)| *value == current);
    row.set_selected(
        selected
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(0),
    );
    row.connect_selected_notify(move |row| {
        if let Some((value, _)) = choices.get(row.selected() as usize) {
            changed(*value);
        }
    });
    row
}
