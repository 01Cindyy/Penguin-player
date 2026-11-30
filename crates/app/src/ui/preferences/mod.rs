//! The preferences dialog. Every change applies immediately.

mod appearance;
mod general;
mod listenbrainz;
mod online;
mod plugins;

use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::context::AppContext;
use crate::ui::icons;

/// Opens the preferences dialog over `parent`.
pub fn present(ctx: &Rc<AppContext>, parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::PreferencesDialog::builder()
        .title("Preferences")
        .search_enabled(false)
        .build();
    dialog.add_css_class("mp-preferences");
    dialog.add(&general::page(ctx));
    dialog.add(&appearance::page(ctx));
    dialog.add(&plugins::page(ctx));
    dialog.present(Some(parent));
}

/// A small flat icon button for a group's header, e.g. "Open Folder".
fn header_button(icon_name: &str, tooltip: &str) -> gtk::Button {
    super::icon_button(icon_name, tooltip, &["flat", "circular"])
}

/// A flat button that opens the page `page` makes over the preferences, such as a
/// plugin's settings. `tooltip` names it.
fn subpage_button(
    tooltip: &str,
    page: impl Fn() -> Option<adw::NavigationPage> + 'static,
) -> gtk::Button {
    let button = super::icon_button(icons::PREFERENCES, tooltip, &["flat"]);
    button.connect_clicked(move |button| {
        let dialog = button
            .ancestor(adw::PreferencesDialog::static_type())
            .and_downcast::<adw::PreferencesDialog>();
        if let Some((dialog, page)) = dialog.zip(page()) {
            dialog.push_subpage(&page);
        }
    });
    button
}

/// A page over the preferences, with a header bar and `groups`.
fn subpage(title: &str, groups: &[adw::PreferencesGroup]) -> adw::NavigationPage {
    let page = adw::PreferencesPage::new();
    for group in groups {
        page.add(group);
    }
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    adw::NavigationPage::builder()
        .title(title)
        .child(&toolbar)
        .build()
}

/// What a plugin or online feature reaches beyond the app, as a row each with what it
/// may do there, and what it sends there in its own words (`privacy`).
fn access_group(privacy: &str, places: &[(&str, &str)]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Access")
        .description(privacy)
        .build();
    for (place, what) in places {
        group.add(
            &adw::ActionRow::builder()
                .title(*place)
                .subtitle(*what)
                .use_markup(false)
                .build(),
        );
    }
    group
}

/// What a site may get, in [`access_group`].
const SITE_ACCESS: &str = "Can receive information about your music";

/// A warning sign at the start of a row, tinted with `style`: `warning` or `error`.
fn alert_icon(style: &str) -> gtk::Image {
    gtk::Image::builder()
        .icon_name(icons::WARNING)
        .css_classes([style])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// Opens `dir` in the file manager, creating it first so there is something to open.
fn open_folder(dir: &Path, widget: &impl IsA<gtk::Widget>) {
    if let Err(err) = std::fs::create_dir_all(dir) {
        log::warn!("Could not create {}: {err}", dir.display());
        toast(widget, "Couldn’t create the folder");
        return;
    }
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(dir)));
    let window = widget.root().and_downcast::<gtk::Window>();
    let widget = widget.as_ref().downgrade();
    launcher.launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Err(err) = result
            && !err.matches(gtk::DialogError::Dismissed)
        {
            log::warn!("Could not open the folder: {err}");
            if let Some(widget) = widget.upgrade() {
                toast(&widget, "Couldn’t open the folder");
            }
        }
    });
}

/// Shows a toast in the preferences dialog around `widget`.
fn toast(widget: &impl IsA<gtk::Widget>, message: &str) {
    let dialog = widget
        .ancestor(adw::PreferencesDialog::static_type())
        .and_downcast::<adw::PreferencesDialog>();
    if let Some(dialog) = dialog {
        dialog.add_toast(crate::context::plain_toast(message));
    }
}
