//! What plugins reach beyond the sandbox: web requests, lyrics and settings, through
//! the real host with a stand-in for the internet.

mod common;

use std::time::Duration;

use common::{FakeWeb, TestDirs, config, ok, start_with, track};
use mp_core::{LyricsSearch, OwnLyrics, PluginPermissions};
use mp_online::HttpResponse;
use mp_plugins::HostEvent;
use serde_json::json;

fn network(hosts: &[&str]) -> PluginPermissions {
    PluginPermissions {
        network: hosts.iter().map(|host| host.to_string()).collect(),
    }
}

const ASKS_FOR_EXAMPLE_COM: &str =
    r#"{ "name": "Web", "permissions": { "network": ["example.com"] } }"#;

#[test]
fn web_requests_go_only_to_allowed_sites() {
    let dirs = TestDirs::new();
    dirs.plugin_with_manifest(
        "web",
        ASKS_FOR_EXAMPLE_COM,
        r#"
        mp.http.get("https://example.com/find", { query = { q = "a b", page = 2 } },
          function(response, err)
            mp.notify(tostring(response.status), response.body)
          end)
        mp.http.get("https://example.com/down", function(response, err)
          mp.notify("failed", err)
        end)
        local ok, problem = pcall(mp.http.get, "https://elsewhere.org/", function() end)
        mp.notify("elsewhere", problem)
        "#,
    );
    let web = FakeWeb::new(|request| {
        if request.url.contains("down") {
            Err("no route to host".into())
        } else {
            Ok(HttpResponse {
                status: 404,
                body: b"nothing here".to_vec(),
                retry_after: None,
            })
        }
    });
    let mut config = config(dirs.plugins(), dirs.data(), &["web"]);
    config
        .permissions
        .insert("web".into(), network(&["example.com"]));
    config.services.http = web.clone();
    let (_host, events) = start_with(config);

    let body = events.notified("elsewhere");
    assert!(body.contains("may not connect to elsewhere.org"), "{body}");
    let mut answers = [events.notification(), events.notification()];
    answers.sort();
    assert_eq!(
        answers,
        [
            ("404".to_owned(), Some("nothing here".to_owned())),
            ("failed".to_owned(), Some("no route to host".to_owned())),
        ]
    );
    let mut urls = web.urls();
    urls.sort();
    assert_eq!(
        urls,
        [
            "https://example.com/down",
            "https://example.com/find?page=2&q=a%20b"
        ]
    );
}

#[test]
fn the_internet_needs_the_users_permission() {
    let dirs = TestDirs::new();
    let code = r#"
        local ok, problem = pcall(mp.http.get, "https://example.com/", function() end)
        mp.notify("refused", problem)
        "#;
    dirs.plugin_with_manifest("asks", ASKS_FOR_EXAMPLE_COM, code);
    dirs.plugin("doesnt-ask", code);
    let web = FakeWeb::new(|_| ok(""));
    let mut config = config(dirs.plugins(), dirs.data(), &["asks", "doesnt-ask"]);
    // Allowed sites a plugin doesn't ask for don't count either.
    config
        .permissions
        .insert("doesnt-ask".into(), network(&["example.com"]));
    config.services.http = web.clone();
    let (_host, events) = start_with(config);

    for _ in 0..2 {
        assert!(
            events
                .notified("refused")
                .contains("may not use the internet")
        );
    }
    assert!(web.urls().is_empty());
}

#[test]
fn settings_have_defaults_and_report_changes() {
    let dirs = TestDirs::new();
    dirs.plugin_with_manifest(
        "tuned",
        r#"{ "name": "Tuned", "settings": [
            { "key": "loud", "type": "boolean", "title": "Loud" },
            { "key": "minutes", "type": "number", "title": "Minutes", "default": 30, "min": 1, "max": 90 }
        ] }"#,
        r#"
        mp.notify("start", tostring(mp.settings.get("loud")) .. " " .. mp.settings.get("minutes"))
        mp.on("setting_changed", function(key, value)
          mp.notify(key, tostring(value) .. " " .. tostring(mp.settings.get(key)))
        end)
        local ok, problem = pcall(mp.settings.get, "nope")
        mp.notify("unknown", problem)
        "#,
    );
    let mut config = config(dirs.plugins(), dirs.data(), &["tuned"]);
    config.settings.insert(
        "tuned".into(),
        serde_json::from_value(json!({ "loud": true })).unwrap(),
    );
    let (host, events) = start_with(config);

    assert_eq!(events.notified("start"), "true 30");
    assert!(
        events
            .notified("unknown")
            .contains("no setting called 'nope'")
    );
    host.set_setting("tuned", "minutes", Some(json!(45)));
    assert_eq!(events.notified("minutes"), "45 45");
    host.set_setting("tuned", "loud", None);
    assert_eq!(events.notified("loud"), "false false");
    host.set_setting("tuned", "missing", Some(json!(1)));
    events.expect_none(Duration::from_millis(100));
}

#[test]
fn lyrics_come_from_plugins_that_find_them() {
    let dirs = TestDirs::new();
    dirs.plugin(
        "finder",
        r#"
        mp.lyrics.provide(function(track, done)
          if track.title == "Song" then
            mp.timer.after(10, function() done("[00:01.00]" .. track.artist) end)
          elseif track.title == "Broken" then
            error("broken finder")
          else
            done(nil)
          end
        end)
        "#,
    );
    let (host, events) = dirs.start(&["finder"]);
    assert_eq!(
        events.next(),
        HostEvent::LyricsSearch(LyricsSearch::Missing)
    );

    host.find_lyrics(1, track(), OwnLyrics::Missing);
    assert_eq!(
        events.next(),
        HostEvent::Lyrics {
            request: 1,
            lyrics: Some("[00:01.00]Artist".into())
        }
    );
    let mut other = track();
    other.title = "Other".into();
    host.find_lyrics(2, other, OwnLyrics::Missing);
    assert_eq!(
        events.next(),
        HostEvent::Lyrics {
            request: 2,
            lyrics: None
        }
    );
    let mut broken = track();
    broken.title = "Broken".into();
    host.find_lyrics(3, broken, OwnLyrics::Missing);
    let (_, message) = events.error();
    assert!(message.contains("broken finder"), "{message}");
    assert_eq!(
        events.next(),
        HostEvent::Lyrics {
            request: 3,
            lyrics: None
        }
    );

    host.set_enabled("finder", false);
    assert_eq!(events.next(), HostEvent::LyricsSearch(LyricsSearch::Off));
    host.find_lyrics(4, track(), OwnLyrics::Missing);
    assert_eq!(
        events.next(),
        HostEvent::Lyrics {
            request: 4,
            lyrics: None
        }
    );
}

#[test]
fn lyrics_finders_replace_only_the_lyrics_they_say() {
    let dirs = TestDirs::new();
    dirs.plugin(
        "finder",
        r#"
        local ok, problem = pcall(mp.lyrics.provide, function() end, { replace = "some" })
        if not ok then mp.notify("refused", problem) end
        mp.lyrics.provide(function(track, done)
          done("[00:01.00] " .. tostring(track.lyrics))
        end, { replace = "untimed" })
        "#,
    );
    let (host, events) = dirs.start(&["finder"]);
    assert!(
        events
            .notified("refused")
            .contains("'replace' must be one of 'none', 'untimed', 'all', not 'some'")
    );
    assert_eq!(
        events.next(),
        HostEvent::LyricsSearch(LyricsSearch::Untimed)
    );

    for (request, own, found) in [
        (1, OwnLyrics::Missing, Some("[00:01.00] nil")),
        (2, OwnLyrics::Untimed, Some("[00:01.00] untimed")),
        (3, OwnLyrics::Timed, None),
    ] {
        host.find_lyrics(request, track(), own);
        assert_eq!(
            events.next(),
            HostEvent::Lyrics {
                request,
                lyrics: found.map(str::to_owned)
            }
        );
    }
}
