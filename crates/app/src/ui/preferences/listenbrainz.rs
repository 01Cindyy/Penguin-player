//! ListenBrainz in the Online group: its row, and its settings page, where an account is
//! connected with its token, and a server that works like ListenBrainz can be named.
//! The switch can only be turned on once an account is connected.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mp_core::ListenBrainzSettings;
use mp_online::listenbrainz::TokenProblem;

use crate::context::AppContext;
use crate::ui::disconnect_on_destroy;

const TITLE: &str = "ListenBrainz";
const DESCRIPTION: &str = "Keeps track of the songs you listen to on your ListenBrainz \
                           profile, which anyone can see.";
const RULES: &str = "A song counts once half of it, or four minutes of it, has played. \
                     Songs shorter than 30 seconds don’t count.";
const PRIVACY: &str = "The title, artist, album, length and track number of each song you \
                       listen to are sent, with when you played it, and so is the song \
                       playing now as it starts. ListenBrainz shows them on your profile \
                       and includes them in its public data, which anyone can see.";
/// Where ListenBrainz users find their token.
const TOKEN_PAGE: &str = "https://listenbrainz.org/settings/";

pub(super) fn row(ctx: &Rc<AppContext>) -> adw::ActionRow {
    let settings = ctx.settings().listenbrainz.clone();
    let weak = Rc::downgrade(ctx);
    let switched = move |on| {
        if let Some(ctx) = weak.upgrade() {
            ctx.update_settings(|settings| settings.listenbrainz.enabled = on);
            ctx.listenbrainz.settings_changed();
        }
    };
    let weak = Rc::downgrade(ctx);
    let (row, switch) = super::online::feature_row(
        TITLE,
        &subtitle(&settings),
        settings.is_active(),
        switched,
        move || weak.upgrade().map(|ctx| page(&ctx)),
    );
    let refresh = glib::clone!(
        #[weak]
        ctx,
        #[weak]
        row,
        #[weak]
        switch,
        move || {
            let settings = ctx.settings().listenbrainz.clone();
            let connected = !settings.token.is_empty();
            switch.set_sensitive(connected);
            switch.set_active(settings.is_active());
            row.set_subtitle(&subtitle(&settings));
        }
    );
    refresh();
    let handler = ctx.listenbrainz.connect_changed(move |_| refresh());
    disconnect_on_destroy(&row, &ctx.listenbrainz, handler);
    row
}

/// The description, and where listens go once an account is connected.
fn subtitle(settings: &ListenBrainzSettings) -> String {
    if settings.token.is_empty() {
        format!("{DESCRIPTION}\nConnect your account in its settings to switch it on")
    } else {
        format!("{DESCRIPTION}\nConnects to {}", host(settings.server_url()))
    }
}

/// The site an API address is on, such as `api.listenbrainz.org`.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

/// The settings page's parts that follow the account and how sending goes.
struct Page {
    ctx: std::rc::Weak<AppContext>,
    connected: adw::ActionRow,
    refused: gtk::Image,
    find: adw::ActionRow,
    token: adw::PasswordEntryRow,
    connect: gtk::Button,
    waiting: adw::ActionRow,
    server: adw::EntryRow,
    site: adw::ActionRow,
}

fn page(ctx: &Rc<AppContext>) -> adw::NavigationPage {
    let account = adw::PreferencesGroup::builder()
        .description(format!("{DESCRIPTION} {RULES}"))
        .build();
    let connected = adw::ActionRow::builder().use_markup(false).build();
    // Added while the token is refused: hidden, it would still indent the row.
    let refused = super::alert_icon("warning");
    let disconnect = gtk::Button::builder()
        .label("Disconnect")
        .valign(gtk::Align::Center)
        .build();
    connected.add_suffix(&disconnect);
    let find = adw::ActionRow::builder()
        .title("Your Token")
        .subtitle("Copy it from your ListenBrainz settings")
        .build();
    find.add_suffix(
        &gtk::LinkButton::builder()
            .uri(TOKEN_PAGE)
            .label("Open ListenBrainz")
            .valign(gtk::Align::Center)
            .build(),
    );
    let token = adw::PasswordEntryRow::builder().title("User Token").build();
    let connect = gtk::Button::builder()
        .label("Connect")
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action"])
        .build();
    token.add_suffix(&connect);
    let waiting = adw::ActionRow::builder().title("Waiting to Send").build();
    for row in [
        connected.upcast_ref::<gtk::Widget>(),
        find.upcast_ref(),
        token.upcast_ref(),
        waiting.upcast_ref(),
    ] {
        account.add(row);
    }

    let server_group = adw::PreferencesGroup::builder()
        .title("Server")
        .description(
            "To send your listens to a server that works like ListenBrainz, such as your \
             own Maloja or Koito, enter the address of its ListenBrainz API, starting with \
             https://. Leave it empty for ListenBrainz.",
        )
        .build();
    let server = adw::EntryRow::builder()
        .title("Server Address")
        .text(ctx.settings().listenbrainz.server.as_str())
        .build();
    server_group.add(&server);

    let access = super::access_group(PRIVACY, &[]);
    let site = adw::ActionRow::builder()
        .subtitle(super::SITE_ACCESS)
        .use_markup(false)
        .build();
    access.add(&site);

    let page = Rc::new(Page {
        ctx: Rc::downgrade(ctx),
        connected,
        refused,
        find,
        token,
        connect,
        waiting,
        server,
        site,
    });
    page.refresh();
    let navigation = super::subpage(TITLE, &[account, server_group, access]);
    let handler = ctx.listenbrainz.connect_changed(glib::clone!(
        #[strong]
        page,
        move |_| page.refresh()
    ));
    disconnect_on_destroy(&navigation, &ctx.listenbrainz, handler);
    page.connect.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.connect_account()
    ));
    page.token.connect_entry_activated(glib::clone!(
        #[weak]
        page,
        move |_| page.connect_account()
    ));
    disconnect.connect_clicked(glib::clone!(
        #[weak]
        ctx,
        move |_| {
            ctx.update_settings(|settings| {
                let server = std::mem::take(&mut settings.listenbrainz.server);
                settings.listenbrainz = ListenBrainzSettings {
                    server,
                    ..ListenBrainzSettings::default()
                };
            });
            ctx.listenbrainz.settings_changed();
        }
    ));
    navigation
}

impl Page {
    /// Shows the account, or how to connect one, and how sending goes.
    fn refresh(&self) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        let settings = ctx.settings().listenbrainz.clone();
        let status = ctx.listenbrainz.status();
        let host = host(settings.server_url());
        let connected = !settings.token.is_empty();
        self.connected.set_visible(connected);
        self.find.set_visible(!connected);
        self.token.set_visible(!connected);
        self.server.set_sensitive(!connected);
        self.connected.set_title(&if settings.user_name.is_empty() {
            "Connected".to_owned()
        } else {
            format!("Connected as {}", settings.user_name)
        });
        match (status.refused, self.refused.parent().is_some()) {
            (true, false) => self.connected.add_prefix(&self.refused),
            (false, true) => self.connected.remove(&self.refused),
            _ => {}
        }
        self.connected.set_subtitle(&if status.refused {
            format!("{host} no longer accepts this token. Disconnect, then connect with a new one.")
        } else {
            host.to_owned()
        });
        self.waiting.set_visible(status.waiting > 0);
        self.waiting.set_subtitle(&format!(
            "{}, sent once {host} can be reached",
            match status.waiting {
                1 => "1 listen".to_owned(),
                count => format!("{count} listens"),
            }
        ));
        self.site.set_title(host);
    }

    /// Checks the token typed in with the server, and connects the account if it's
    /// accepted.
    fn connect_account(self: &Rc<Self>) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        let token = self.token.text().trim().to_owned();
        if token.is_empty() {
            super::toast(&self.connect, "Paste your user token first");
            return;
        }
        let server = self.server.text().trim().to_owned();
        let url = ListenBrainzSettings::url_of(&server).to_owned();
        if !url.starts_with("https://") {
            super::toast(&self.connect, "The server address must start with https://");
            return;
        }
        self.connect.set_sensitive(false);
        let page = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let checked = ctx.listenbrainz.validate(url.clone(), token.clone()).await;
            let host = host(&url);
            let page = page.upgrade();
            if let Some(page) = &page {
                page.connect.set_sensitive(true);
            }
            let toast = |message: &str| {
                if let Some(page) = &page {
                    super::toast(&page.connect, message);
                }
            };
            match checked {
                Ok(user_name) => {
                    if let Some(page) = &page {
                        page.token.set_text("");
                    }
                    ctx.update_settings(|settings| {
                        settings.listenbrainz = ListenBrainzSettings {
                            enabled: true,
                            token,
                            user_name,
                            server,
                        };
                    });
                    ctx.listenbrainz.settings_changed();
                }
                Err(TokenProblem::Refused) => toast(&format!("{host} didn’t accept this token")),
                Err(TokenProblem::Unreachable(why)) => {
                    log::warn!("Could not check the token with {url}: {why}");
                    toast(&format!("Couldn’t check the token with {host}"));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_come_from_api_addresses() {
        assert_eq!(host("https://api.listenbrainz.org"), "api.listenbrainz.org");
        assert_eq!(
            host("https://music.example.com/apis/listenbrainz"),
            "music.example.com"
        );
        assert_eq!(host("music.example.com"), "music.example.com");
    }
}
