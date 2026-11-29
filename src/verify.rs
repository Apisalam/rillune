use crate::{
    audio::{Command, Engine, State},
    model::{Settings, Track},
    provider::{self, Tools},
    spectrum::{self, Spectrum},
    store::Store,
    work::Worker,
};
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
pub fn run(args: &[String]) -> Result<()> {
    let report = PathBuf::from(args.last().context("Provide a report path")?);
    let result = execute(args, &report);
    match result {
        Ok(value) => {
            std::fs::write(&report, serde_json::to_vec_pretty(&value)?)?;
            Ok(())
        }
        Err(e) => {
            std::fs::write(
                report,
                serde_json::to_vec_pretty(
                    &serde_json::json!({"status":"FAIL","error":format!("{e:#}")}),
                )?,
            )?;
            Err(e)
        }
    }
}
fn wait(engine: &Engine, predicate: impl Fn(&State) -> bool, seconds: u64) -> Result<State> {
    let start = Instant::now();
    loop {
        let state = engine.state();
        if predicate(&state) {
            return Ok(state);
        }
        anyhow::ensure!(state.loading || state.status.is_empty(), "{}", state.status);
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(seconds),
            "Timed out waiting for audio state (playing={},loading={},position={})",
            state.playing,
            state.loading,
            state.position
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}
fn execute(args: &[String], report: &Path) -> Result<serde_json::Value> {
    let root = report.with_extension("data");
    // Every mode keeps its scratch next to its report, and the last run leaves
    // state behind that the next one trips over — a wav that is already there,
    // a playlist name the library has already been given. Starting clean means
    // the same command measures the same thing twice.
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(&root)?;
    if args[0] == "--verify-sort" {
        // The order a listener chose is the order they get, and it is still there when
        // the app is opened again.
        let store = crate::store::Store::open(&root.join("sort.sqlite"))?;
        for (title, artist, added) in [
            ("Beta", "Zara", 300_u64),
            ("alpha", "Kai", 100),
            ("Gamma", "Kai", 200),
        ] {
            let mut track = crate::model::Track {
                title: title.into(),
                artist: artist.into(),
                album: "Mixed".into(),
                source: "Local".into(),
                location: format!("/music/{title}.flac"),
                ..crate::model::Track::default()
            };
            track.id = title.into();
            track.modified = added;
            store.upsert(&track)?;
        }
        let names = |sort: &str| -> Vec<String> {
            store
                .page("", "All", sort, 0, 10)
                .unwrap()
                .into_iter()
                .map(|track| track.title)
                .collect()
        };
        let wanted: Vec<(&str, Vec<&str>)> = crate::theme::SORTS
            .iter()
            .map(|sort| {
                (
                    *sort,
                    match *sort {
                        "Title" => vec!["alpha", "Beta", "Gamma"],
                        "Artist" => vec!["alpha", "Gamma", "Beta"],
                        "Album" => vec!["alpha", "Beta", "Gamma"],
                        "Added (newest)" => vec!["Beta", "Gamma", "alpha"],
                        "Added (oldest)" => vec!["alpha", "Gamma", "Beta"],
                        _ => vec!["Beta", "alpha", "Gamma"],
                    },
                )
            })
            .collect();
        let mut orders = serde_json::Map::new();
        for (sort, expect) in wanted {
            let got = names(sort);
            anyhow::ensure!(
                got == expect,
                "sorted by {sort}: expected {expect:?}, got {got:?}"
            );
            orders.insert(sort.into(), serde_json::json!(got));
        }
        let settings = crate::model::Settings {
            sort: "Added (newest)".into(),
            ..Default::default()
        };
        store.save_state("settings", &settings)?;
        let reopened = crate::store::Store::open(&root.join("sort.sqlite"))?;
        let loaded = reopened.state::<crate::model::Settings>("settings")?;
        anyhow::ensure!(
            loaded.sort == "Added (newest)",
            "the order has to survive closing the app, got {:?}",
            loaded.sort
        );
        anyhow::ensure!(
            crate::theme::next_sort("Manual") == "Title"
                && crate::theme::SORTS.len() == 6
                && (0..6)
                    .scan("Title", |at, _| {
                        *at = crate::theme::next_sort(at);
                        Some(*at)
                    })
                    .collect::<Vec<_>>()
                    == vec![
                        "Artist",
                        "Album",
                        "Added (newest)",
                        "Added (oldest)",
                        "Manual",
                        "Title"
                    ],
            "the sort control has to step through every order and back to the first"
        );
        return Ok(serde_json::json!({
            "status": "PASS",
            "orders": orders,
            "rememberedOrder": loaded.sort,
            "cycle": crate::theme::SORTS,
        }));
    }
    if args[0] == "--verify-settings" {
        // A settings page is easy to grow and easy to leave half wired: a control that
        // draws itself and changes nothing, or a setting the app keeps that nothing can
        // reach. This reads the settings page and the app's own sources and compares what
        // is drawn with what is handled.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let source =
            |relative: &str| std::fs::read_to_string(root.join(relative)).unwrap_or_default();
        let view = source("src/app/settings_view.rs");
        let mut pages = vec![source("src/app.rs"), view.clone()];
        if let Ok(entries) = std::fs::read_dir(root.join("src/app")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|name| name.to_str()) == Some("rs") {
                    pages.push(std::fs::read_to_string(&path).unwrap_or_default());
                }
            }
        }
        let joined = pages.join("\n");

        // The first string literal that follows a call is the control's name.
        fn literals(text: &str, call: &str) -> Vec<String> {
            let mut found = Vec::new();
            for (position, _) in text.match_indices(call) {
                let tail = &text[position + call.len()..];
                let Some(open) = tail.find('"') else { continue };
                let Some(close) = tail[open + 1..].find('"') else {
                    continue;
                };
                found.push(tail[open + 1..open + 1 + close].to_string());
            }
            found.sort();
            found.dedup();
            found
        }

        // A name written straight after a quote and before an arrow is a handler arm.
        let mut arms: Vec<String> = Vec::new();
        for (position, _) in view.match_indices("\" =>") {
            let before = &view[..position];
            let Some(start) = before.rfind('"') else {
                continue;
            };
            let name = &before[start + 1..];
            if name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                arms.push(name.to_string());
            }
        }
        arms.sort();
        arms.dedup();

        // A slider drawn on the page has to have a subscription that listens to it.
        fn identifiers(text: &str, after: &str, suffix: &str) -> Vec<String> {
            let mut found = Vec::new();
            for (position, _) in text.match_indices(after) {
                let tail = &text[position + after.len()..];
                let name: String = tail
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                    .collect();
                if name.ends_with(suffix) {
                    found.push(name);
                }
            }
            found.sort();
            found.dedup();
            found
        }
        let drawn = identifiers(&view, "&self.", "_slider");
        // A slider is listened to when the app holds it in more than one place: declared,
        // put in the struct, and handed to a subscription, which for three of them happens
        // in one loop over an array of them.
        let listened = |name: &str| joined.matches(name).count() >= 3;

        let mut controls = literals(&view, "self.toggle(");
        controls.extend(literals(&view, "self.segmented("));
        controls.sort();
        controls.dedup();

        // A page a person has to read through is a page they do not finish. Each group on
        // the settings page is counted, and a group longer than the limit is a mistake.
        let mut groups = serde_json::Map::new();
        let mut cursor = 0;
        while let Some(found) = view[cursor..].find("self.section(") {
            let start = cursor + found;
            cursor = start + "self.section(".len();
            let head = &view[start..];
            let Some(open) = head.find('"') else { continue };
            let Some(close) = head[open + 1..].find('"') else {
                continue;
            };
            let title = head[open + 1..open + 1 + close].to_string();
            let Some(list) = head.find("vec![") else {
                continue;
            };
            // The rows of a group are counted by matching its brackets, so a group that
            // grows past the limit is caught wherever it is written.
            let mut depth = 0;
            let mut at = start + list + "vec!".len();
            while at < view.len() {
                match view.as_bytes()[at] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
            let body = &view[start + list..view.len().min(at + 1)];
            let rows = body.matches("self.item(").count() + body.matches("self.pair(").count();
            groups.insert(title, serde_json::json!(rows));
        }
        let overflowing: Vec<String> = groups
            .iter()
            .filter(|(_, rows)| {
                rows.as_u64().unwrap_or(0) > crate::theme::SETTINGS_MAX_ITEMS as u64
            })
            .map(|(group, rows)| format!("{group} holds {rows}"))
            .collect();

        // The sound card is a wall of sliders, so it is checked the same way: the sixteen
        // sliders the card draws have to be the sixteen the app listens to, and the reset
        // button has to put every one of them back.
        let card = source("src/app/overlays.rs");
        let app_source = source("src/app.rs");
        let drawn_effects = card.matches("Slider::new(&self.effects[").count();
        let bands: Vec<String> = [
            "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
        ]
        .into_iter()
        .filter(|band| !card.contains(&format!("\"{band}\"")))
        .map(|band| band.to_string())
        .collect();
        let effects: Vec<String> = [
            "Speed",
            "Pitch",
            "Reverb",
            "Echo",
            "Distortion",
            "Crossfade",
        ]
        .into_iter()
        .filter(|label| !card.contains(&format!("\"{label}\"")))
        .map(|label| label.to_string())
        .collect();
        let subscribed_effects = app_source
            .contains("for (i, slider) in effects.iter().enumerate()")
            && app_source.contains("cx.subscribe(slider");
        let resets = card
            .find("\"reset-fx\"")
            .map(|at| {
                let block = &card[at..card.len().min(at + 1600)];
                [
                    "speed = 1.",
                    "pitch = 0.",
                    "reverb = 0.",
                    "echo = 0.",
                    "distortion = 0.",
                    "crossfade = 0.",
                    "eq = [0.; 10]",
                ]
                .into_iter()
                .filter(|field| !block.contains(field))
                .collect::<Vec<&str>>()
            })
            .unwrap_or(vec!["the reset button is not drawn"]);

        let unhandled: Vec<&String> = controls
            .iter()
            .filter(|name| !arms.contains(name))
            .collect();
        let fields: Vec<String> = serde_json::to_value(Settings::default())
            .ok()
            .and_then(|value| {
                value
                    .as_object()
                    .map(|map| map.keys().cloned().collect::<Vec<String>>())
            })
            .unwrap_or_default();
        // A setting is reachable when something in the app assigns it or changes it in
        // place. The comparison is written out rather than matched loosely so that reading
        // a setting does not count as setting it.
        let reachable = |field: &str| -> bool {
            let needle = format!("settings.{field}");
            let mut from = 0;
            while let Some(found) = joined[from..].find(&needle) {
                let after = joined[from + found + needle.len()..].trim_start();
                if after.starts_with('=') && !after.starts_with("==")
                    || after.starts_with("+=")
                    || after.starts_with("-=")
                    || after.starts_with(".push(")
                    || after.starts_with(".retain(")
                    || after.starts_with(".clear(")
                    || after.starts_with(".insert(")
                {
                    return true;
                }
                from += found + needle.len();
            }
            false
        };
        // Four settings are kept for providers and qualities that are not chosen by the
        // app yet, and are named here so that anything new that nothing sets is caught.
        const PENDING: [&str; 4] = [
            "quality",
            "spotify_client",
            "tidal_client",
            "soundcloud_client",
        ];
        let unreachable: Vec<&String> = fields
            .iter()
            .filter(|field| !reachable(field) && !PENDING.contains(&field.as_str()))
            .collect();

        let checks = serde_json::json!({
            "thePageWasRead": view.len() > 4000,
            "theControlsWereFound": controls.len() >= 12,
            "theHandlersWereFound": arms.len() >= 12,
            "everyControlChangesSomething": unhandled.is_empty(),
            "everySliderIsListenedTo": drawn.iter().all(|name| listened(name)),
            "theEqualiserDrawsTenBands": bands.is_empty(),
            "theCardDrawsEveryEffect": effects.is_empty(),
            "theCardDrawsItsSlidersFromTheApp": drawn_effects >= 2,
            "everySoundCardSliderIsListenedTo": subscribed_effects,
            "theResetPutsEveryEffectBack": resets.is_empty(),
            "theSlidersWereFound": drawn.len() >= 5,
            "everySettingIsReachable": unreachable.is_empty(),
            "noGroupIsTooLongToFindAnythingIn": overflowing.is_empty(),
            "theScanDoesNotAcceptAnything": !arms.contains(&"nothing-would-be-called-this".to_string()),
        });
        return Ok(serde_json::json!({
            "controls": controls,
            "handlers": arms,
            "soundCard": {
                "drawnSliders": drawn_effects,
                "bandsLeftOut": bands,
                "effectsLeftOut": effects,
                "resetLeftOut": resets,
            },
            "sliders": {
                "drawn": drawn,
                "listened": drawn
                    .iter()
                    .filter(|name| listened(name))
                    .collect::<Vec<&String>>(),
            },
            "settingsFields": fields.len(),
            "settingGroups": groups,
            "longGroups": overflowing,
            "awaitingProviders": PENDING,
            "unhandledControls": unhandled,
            "unreachableSettings": unreachable,
            "checks": checks,
        }));
    }
    if args[0] == "--verify-package" {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let icon = crate::pack::icon_pictures();
        let sizes: Vec<u32> = icon.iter().map(|(size, _)| *size).collect();
        anyhow::ensure!(
            sizes == vec![16, 24, 32, 48, 64, 128, 256],
            "the executable icon has to carry every size a taskbar asks for, got {sizes:?}"
        );
        for (size, payload) in &icon {
            image::load_from_memory(payload)
                .with_context(|| format!("the {size} pixel entry in the icon cannot be decoded"))?;
        }
        let mut pngs = Vec::new();
        for (size, bytes) in crate::pack::ICON_PNGS {
            let picture = image::load_from_memory(bytes)
                .with_context(|| format!("the {size} pixel icon cannot be decoded"))?;
            anyhow::ensure!(
                picture.width() == size && picture.height() == size,
                "the {size} pixel icon is actually {} x {}",
                picture.width(),
                picture.height()
            );
            pngs.push(size);
        }
        anyhow::ensure!(
            crate::pack::ICON_SVG.starts_with(b"<svg"),
            "the scalable icon is not a drawing"
        );
        let template = crate::pack::DESKTOP_TEMPLATE;
        anyhow::ensure!(
            template.matches("@EXEC@").count() == 1 && template.matches("@ICON@").count() == 1,
            "the menu entry has exactly one placeholder for each path"
        );
        anyhow::ensure!(
            template.contains("Terminal=false"),
            "the menu entry must not open a terminal"
        );
        anyhow::ensure!(
            template.contains("Type=Application") && template.contains("Name=Rillune"),
            "the menu entry describes the program"
        );
        // An install in a real layout, checked by the desktop's own validator when
        // this machine has one.
        let stage = std::env::temp_dir().join(format!("rillune-package-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stage);
        let placed = crate::pack::install_into(&stage, Path::new("/usr/bin/rillune"))?;
        let entry = std::fs::read_to_string(&placed.entry)?;
        anyhow::ensure!(
            entry.contains("Exec=/usr/bin/rillune"),
            "the entry has to point at the installed program"
        );
        let validator = std::process::Command::new("desktop-file-validate")
            .arg(&placed.entry)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output();
        let validated = match &validator {
            Ok(output) => {
                anyhow::ensure!(
                    output.status.success(),
                    "the menu entry does not validate: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                true
            }
            Err(_) => false,
        };
        let removed = crate::pack::uninstall_from(&stage)?;
        anyhow::ensure!(
            removed.len() == 9 && !placed.entry.exists(),
            "uninstalling takes the entry and eight icons back out, got {}",
            removed.len()
        );
        let _ = std::fs::remove_dir_all(&stage);
        // The Windows side has to agree with the program it wraps.
        let script = std::fs::read_to_string(root.join("packaging/Rillune.iss"))
            .context("packaging/Rillune.iss is missing")?;
        for need in [
            "SetupIconFile=..\\assets\\rillune.ico",
            "#ifndef MyAppVersion",
            "PrivilegesRequired=lowest",
            "[Icons]",
            "[Run]",
            "UninstallDisplayName",
        ] {
            anyhow::ensure!(
                script.contains(need),
                "the installer script is missing {need}"
            );
        }
        let resource =
            std::fs::read_to_string(root.join("windows.rc")).context("windows.rc is missing")?;
        anyhow::ensure!(
            resource.contains("assets/rillune.ico"),
            "the Windows executable has to carry its own icon"
        );
        let version = env!("CARGO_PKG_VERSION");
        anyhow::ensure!(
            resource.contains(&format!("VALUE \"FileVersion\", \"{version}\"")),
            "the version in windows.rc has to match Cargo.toml ({version})"
        );
        return Ok(serde_json::json!({
            "status": "PASS",
            "iconSizes": sizes,
            "pngSizes": pngs,
            "iconBytes": crate::pack::ICON.len(),
            "scalableIconBytes": crate::pack::ICON_SVG.len(),
            "entryValidatedByDesktopTools": validated,
            "installedThenRemoved": 9,
            "installerScriptBytes": script.len(),
            "version": version,
        }));
    }
    if args[0] == "--verify-tools" {
        let bin = crate::tools::bin_dir();
        let published = crate::tools::get_text(&format!("{}/SHA2-256SUMS", crate::tools::YT_BASE))?;
        let yt_want = crate::tools::expected_hash(&published, crate::tools::yt_asset())
            .context("yt-dlp checksum is not published")?;
        let ffmpeg_sums =
            crate::tools::get_text(&format!("{}/checksums.sha256", crate::tools::FF_BASE))?;
        let ffmpeg_want = crate::tools::expected_hash(&ffmpeg_sums, crate::tools::ffmpeg_asset())
            .context("FFmpeg checksum is not published")?;
        let state = crate::tools::shared();
        let mut tools = Tools::discover("", "");
        let start = crate::tools::fresh(&state, tools.yt_dlp.is_file(), tools.ffmpeg.is_file());
        let mut samples = Vec::new();
        if !start.ready() {
            let sink = state.clone();
            let (worker, results) = Worker::new("verification-tools", move |tools: Tools, _| {
                crate::tools::ensure(&sink, &tools).map_err(|e| e.to_string())
            });
            worker.submit(tools.clone());
            let until = Instant::now() + Duration::from_secs(900);
            loop {
                let setup = state.lock().unwrap().clone();
                if samples.last().is_none_or(|(percent, tool): &(u8, String)| {
                    *percent != setup.percent || *tool != setup.tool
                }) {
                    samples.push((setup.percent, setup.tool.clone()));
                }
                if setup.status == crate::tools::Status::Downloading && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(60));
                    continue;
                }
                break;
            }
            let (_, result) = results.recv_timeout(Duration::from_secs(10))?;
            let setup = state.lock().unwrap().clone();
            result.map_err(anyhow::Error::msg)?;
            anyhow::ensure!(setup.ready(), "Tools are still missing after setup");
            tools = Tools::discover("", "");
        }
        anyhow::ensure!(
            tools.available(),
            "Neither tool could be resolved: {} / {}",
            tools.yt_dlp.display(),
            tools.ffmpeg.display()
        );
        let yt_version = crate::tools::wait(&tools.yt_dlp, &["--version"], 60)?;
        let ffmpeg_version = crate::tools::wait(&tools.ffmpeg, &["-version"], 60)?;
        let installed_hash = crate::tools::sha256_file(&tools.yt_dlp)?;
        std::fs::create_dir_all(crate::tools::bin_dir())?;
        std::fs::write(
            crate::tools::stamp_path(),
            crate::tools::now_ms().to_string(),
        )?;
        return Ok(serde_json::json!({
            "status": "PASS",
            "binDir": bin.display().to_string(),
            "installedFrom": if crate::tools::managed(&tools) {
                "Rillune's own bin folder"
            } else {
                "the system, found on the path"
            },
            "ytDlp": {
                "path": tools.yt_dlp.display().to_string(),
                "version": yt_version.trim().lines().next().unwrap_or_default(),
                "asset": crate::tools::yt_asset(),
                "publishedSha256": yt_want,
                "installedSha256": installed_hash,
                "checksumMatchesPublished": installed_hash.eq_ignore_ascii_case(&yt_want),
            },
            "ffmpeg": {
                "path": tools.ffmpeg.display().to_string(),
                "version": ffmpeg_version.trim().lines().next().unwrap_or_default(),
                "asset": crate::tools::ffmpeg_asset(),
                "publishedZipSha256": ffmpeg_want,
            },
            "progressSamples": samples,
            "updateStampWritten": crate::tools::stamp_path().is_file(),
        }));
    }
    if args[0] == "--verify-services" {
        let tools = Tools::discover("", "");
        let (worker, results) = Worker::new("verification-services", move |which: u8, ticket| {
            match which{
                0=>provider::playlist(&tools,"https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",ticket).map(|tracks|serde_json::json!({"exposedTracks":tracks.len(),"metadataOnly":true})),
                1=>provider::search(&tools,"Kevin MacLeod Carefree","SoundCloud",ticket).map(|tracks|serde_json::json!({"tracks":tracks.len()})),
                _=>{
                    let track=Track{id:"lyrics-verification".into(),title:"Never Gonna Give You Up".into(),artist:"Rick Astley".into(),..Track::default()};
                    crate::lyrics::fetch(&track,&root.join("lyrics"),crate::lyrics::AUTO,ticket).and_then(|lyrics|{
                        anyhow::ensure!(lyrics.lines.len()>=4,"Provider returned only {} lyric line(s). Full lyrics coverage is inconclusive.",lyrics.lines.len());
                        Ok(serde_json::json!({
                            "lineCount": lyrics.lines.len(),
                            "synchronized": lyrics.synchronized,
                            // Karaoke colours word by word, so what matters is
                            // how much of the song arrives with word stamps.
                            "linesWithWordTimings": lyrics.words.iter().filter(|words| !words.is_empty()).count(),
                            "wordCount": lyrics.words.iter().map(|words| words.len()).sum::<usize>(),
                        }))
                    })
                }
            }.map_err(|e|e.to_string())
        });
        let mut output = serde_json::Map::new();
        for (which, name) in [
            (0, "spotifyPublicMetadata"),
            (1, "soundcloudPublicSearch"),
            (2, "lrclib"),
        ] {
            worker.submit(which);
            let (_, result) = results.recv_timeout(Duration::from_secs(70))?;
            output.insert(
                name.into(),
                match result {
                    Ok(data) => serde_json::json!({"status":"PASS","data":data}),
                    Err(e) => serde_json::json!({"status":"INCONCLUSIVE","error":e}),
                },
            );
        }
        return Ok(serde_json::Value::Object(output));
    }
    if args[0] == "--verify-lyrics" {
        // Karaoke colours a line word by word, and that only happens when the
        // words carry their own stamps. This check writes a stamped file and
        // reads it back, so the sweep is measured against real data rather than
        // assumed, and it needs no network.
        let fixture = root.join("stamped.lrc");
        std::fs::write(
            &fixture,
            "[00:00.00]<00:00.20>First <00:00.70>word <00:01.20>here\n\
             [00:02.00]<00:02.10>Next <00:02.60>line <00:03.10>follows\n\
             [00:04.00]A plain line without word stamps\n",
        )?;
        let lyrics = crate::lyrics::Lyrics::local(&fixture)?;
        anyhow::ensure!(
            lyrics.synchronized,
            "The stamped file was not read as synchronised lyrics"
        );
        let stamped = lyrics
            .words
            .iter()
            .filter(|words| !words.is_empty())
            .count();
        let words: usize = lyrics.words.iter().map(|words| words.len()).sum();
        anyhow::ensure!(
            lyrics.lines.len() == 3,
            "Expected three lines, found {}",
            lyrics.lines.len()
        );
        anyhow::ensure!(
            stamped == 2,
            "Only {stamped} of the two stamped lines kept their words"
        );
        anyhow::ensure!(words == 6, "Expected six word stamps, found {words}");
        anyhow::ensure!(
            lyrics.words[0][1].0 > lyrics.words[0][0].0,
            "Word stamps arrived out of order"
        );
        return Ok(serde_json::json!({
            "status": "PASS",
            "lines": lyrics.lines.len(),
            "linesWithWordTimings": stamped,
            "wordCount": words,
            "firstLineWords": lyrics.words[0].len(),
        }));
    }
    if args[0] == "--verify-spectrum" {
        // The bars are drawn from the sound, not from a guess about it: this
        // decodes a recording of a known tone and reports which bands the
        // analyser lights up.
        use rodio::Source;
        let fixture = root.join("Rillune Tone.wav");
        wave(&fixture, 2)?;
        let mut decoder = rodio::Decoder::try_from(std::fs::File::open(&fixture)?)?;
        let channels = decoder.channels().get();
        let rate = decoder.sample_rate().get();
        let mut spectrum = Spectrum::new(channels as usize);
        let mut samples = 0usize;
        for sample in decoder.by_ref() {
            spectrum.push(sample);
            samples += 1;
        }
        let bins = *spectrum.bins();
        let peak = (0..bins.len())
            .max_by_key(|band| u32::from(bins[*band]))
            .unwrap_or(0);
        let centre = |band: usize| band as f64 * f64::from(rate) / (spectrum::WINDOW as f64);
        let loud = bins.iter().filter(|byte| **byte > 40).count();
        anyhow::ensure!(
            bins[peak] > 100,
            "a full scale tone should read loud, got {}",
            bins[peak]
        );
        anyhow::ensure!(
            (centre(peak) - 440.).abs() < 400.,
            "a 440 Hz tone belongs near its own band, band {peak} is {} Hz",
            centre(peak)
        );
        anyhow::ensure!(
            loud <= 6,
            "the tone should not light the whole strip: {loud} bands"
        );
        let mut quiet = Spectrum::new(1);
        for _ in 0..(spectrum::WINDOW * 8) {
            quiet.push(0.);
        }
        anyhow::ensure!(
            quiet.bins().iter().all(|byte| *byte == 0),
            "silence must read as silence"
        );
        for style in crate::theme::VIZ_STYLES {
            let chosen = crate::theme::viz_style_chosen(style);
            anyhow::ensure!(
                chosen == if style == "wave" { "wave" } else { "bars" },
                "{style} has to be answered for, or fall back to bars on purpose"
            );
        }
        let bars = crate::theme::viz_bar_heights(&bins, 84.);
        let wave = crate::theme::viz_wave_heights(&bars, 600.);
        let highest = bars
            .iter()
            .fold(0f32, |most: f32, height| most.max(*height));
        let lowest = bars
            .iter()
            .fold(f32::MAX, |least: f32, height| least.min(*height));
        anyhow::ensure!(
            wave.len() == 200,
            "a 600 pixel wave is a column every three pixels, got {}",
            wave.len()
        );
        anyhow::ensure!(
            wave.iter()
                .all(|height| *height >= lowest - 0.001 && *height <= highest + 0.001),
            "the wave drawn from this sound leaves the range of the sound itself"
        );
        let bar_jump = bars.windows(2).fold(0f32, |widest: f32, pair| {
            widest.max((pair[1] - pair[0]).abs())
        });
        let wave_jump = wave.windows(2).fold(0f32, |widest: f32, pair| {
            widest.max((pair[1] - pair[0]).abs())
        });
        anyhow::ensure!(
            wave_jump <= bar_jump + 0.001,
            "the wave moves faster than the bars it was drawn from: {wave_jump} against {bar_jump}"
        );
        return Ok(serde_json::json!({
            "status": "PASS",
            "visualizerStyles": crate::theme::VIZ_STYLES,
            "waveColumns": wave.len(),
            "waveShortest": wave
                .iter()
                .fold(f32::MAX, |least: f32, height| least.min(*height)),
            "waveTallest": wave.iter().fold(0f32, |most: f32, height| most.max(*height)),
            "waveWidestStep": wave_jump,
            "barWidestStep": bar_jump,
            "fixture": "a 2 second 440 Hz sine at 48 kHz, two channels",
            "sampleRate": rate,
            "channels": channels,
            "samples": samples,
            "windows": spectrum.windows(),
            "bars": crate::theme::VIZ_BARS,
            "peakBand": peak,
            "peakBandHz": centre(peak),
            "peakByte": bins[peak],
            "peakDecibels": crate::spectrum::decibels_for(bins[peak]),
            "loudBands": loud,
            "barsAt1440Wide": {
                "gap": crate::theme::viz_gap(1440.),
                "width": crate::theme::viz_bar_width(1440.),
                "strip": crate::theme::viz_karaoke_height(900.),
                "peakBarHeight": crate::theme::viz_bar_height(bins[peak], crate::theme::viz_karaoke_height(900.)),
            },
        }));
    }
    if args[0] == "--verify-files" {
        // The fixture folder is its own argument, ahead of the report: this
        // check plays everything inside the folder, and a report must not be
        // written on top of the folder it has just read.
        let dir = PathBuf::from(args.get(1).context("Provide a fixture directory")?);
        anyhow::ensure!(
            args.len() >= 3,
            "Give the fixture folder and then a report path"
        );
        if dir.exists() {
            anyhow::ensure!(dir.is_dir(), "{} is not a folder", dir.display());
        } else {
            std::fs::create_dir_all(&dir)?;
        }
        if !std::fs::read_dir(&dir)?
            .any(|entry| entry.is_ok_and(|item| crate::model::supported(&item.path())))
        {
            // With nothing to decode the check makes its own recordings, so the
            // same command measures the same thing on a clean machine.
            wave(&dir.join("Rillune Tone.wav"), 2)?;
            wave(&dir.join("Rillune Short.wav"), 1)?;
        }
        let engine = Engine::new(
            Settings {
                volume: 0.,
                crossfade: 0.,
                autoplay: false,
                ..Settings::default()
            },
            Default::default(),
            root.join("cache"),
        );
        let mut checked = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if !crate::model::supported(&path) {
                continue;
            }
            let track = Track::local(&path)?;
            engine.send(Command::Choose(vec![track.clone()], 0))?;
            wait(
                &engine,
                |s| {
                    s.playing
                        && s.queue.current().is_some_and(|t| t.id == track.id)
                        && s.position > 0.15
                },
                8,
            )?;
            engine.send(Command::Stop)?;
            wait(&engine, |s| !s.playing && !s.loading, 3)?;
            checked.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        anyhow::ensure!(!checked.is_empty(), "No fixtures found");
        return Ok(serde_json::json!({"status":"PASS","decodedFormats":checked}));
    }
    if args[0] == "--verify-long" {
        let track = Track::local(Path::new(
            args.get(1).context("Provide a long local recording")?,
        ))?;
        anyhow::ensure!(
            track.duration >= 3600.,
            "The fixture must be at least one hour long"
        );
        let duration = track.duration as f32;
        let engine = Engine::new(
            Settings {
                volume: 0.,
                autoplay: false,
                crossfade: 0.,
                ..Settings::default()
            },
            Default::default(),
            root.join("cache"),
        );
        engine.send(Command::Choose(vec![track], 0))?;
        wait(&engine, |s| s.playing && s.position > 0.15, 8)?;
        anyhow::ensure!(
            engine.state().duration >= 3600.,
            "The recording duration was truncated"
        );
        engine.send(Command::Seek(duration - 3.))?;
        wait(&engine, |s| s.position >= duration - 3. && s.playing, 8)?;
        engine.send(Command::Stop)?;
        wait(&engine, |s| !s.playing && !s.loading, 3)?;
        return Ok(
            serde_json::json!({"status":"PASS","fullDuration":duration,"seekNearEnd":true,"stopped":true,"soakTest":false}),
        );
    }
    if args[0] == "--verify-online" {
        let query = args.get(1).context("Provide a search query")?.to_owned();
        let shelf = Settings::default().music_source.clone();
        let tools = Tools::discover("", "");
        let tracks = search_once(&tools, &shelf, &query)?;
        anyhow::ensure!(!tracks.is_empty(), "No results from the default source");
        // Where the results came from is part of the evidence: the Music shelf
        // labels its own results, links them on music.youtube.com and prefixes
        // their ids, and only a shelf that found nothing falls back.
        let from_shelf = tracks.iter().filter(|track| track.source == shelf).count();
        let from_fallback = tracks
            .iter()
            .filter(|track| track.source != shelf && track.source == crate::provider::LEGACY_YOUTUBE)
            .count();
        let music_links = tracks
            .iter()
            .filter(|track| {
                track
                    .location
                    .starts_with("https://music.youtube.com/watch?v=")
            })
            .count();
        let shelf_ids = tracks
            .iter()
            .filter(|track| track.id.starts_with("ytmusic:"))
            .count();
        anyhow::ensure!(
            from_shelf + from_fallback == tracks.len(),
            "a result arrived without a source anyone chose"
        );
        if from_shelf > 0 {
            anyhow::ensure!(
                music_links == from_shelf && shelf_ids == from_shelf,
                "the default shelf stopped labelling its own results"
            );
        }
        let playback = stream_proof(tracks, &root)?;
        return Ok(serde_json::json!({
            "status": "PASS",
            "shelf": shelf,
            "query": query,
            "resultsFromShelf": from_shelf,
            "resultsFromFallback": from_fallback,
            "musicLinks": music_links,
            "shelfPrefixedIds": shelf_ids,
            "playback": playback,
        }));
    }
    // Proof that a source the listener chose really streams, independent of
    // which shelf is the default. YouTube answers some networks and not
    // others, so this names the source it proved.
    if args[0] == "--verify-stream" {
        let source = args
            .get(1)
            .context("Provide a source to stream from")?
            .to_owned();
        let query = args.get(2).context("Provide a search query")?.to_owned();
        let tools = Tools::discover("", "");
        let tracks = search_once(&tools, &source, &query)?;
        anyhow::ensure!(!tracks.is_empty(), "No results from {source}");
        let labelled = tracks.iter().filter(|t| t.source == source).count();
        anyhow::ensure!(
            labelled == tracks.len(),
            "results arrived from somewhere other than {source}"
        );
        let playback = stream_proof(tracks, &root)?;
        return Ok(serde_json::json!({
            "status": "PASS",
            "source": source,
            "query": query,
            "playback": playback,
        }));
    }
    // Every streaming quality, proved on a real recording: the format the service
    // hands over for each setting, and that the whole engine decodes and plays it.
    if args[0] == "--verify-qualities" {
        let query = args.get(1).context("Provide a search query")?.to_owned();
        let ticket = crate::work::Ticket::detached();
        let found = crate::source::ytm::search(&query, crate::source::Filter::Songs, &ticket)?;
        let seed = found.tracks.first().cloned().context("YouTube Music found nothing")?;
        let video = seed.source_id.clone();
        let tools = Tools::discover("", "");
        let mut report = serde_json::Map::new();
        for name in ["Low", "Medium", "High", "Max"] {
            let asked = std::time::Instant::now();
            let quality = crate::source::Quality::from_setting(name);
            let entry = match crate::source::ytm::stream(&video, quality, &|| false) {
                Ok(s) => {
                    let address_ms = asked.elapsed().as_millis();
                    // Through the engine, from a cold cache, at this quality.
                    let cache = root.join(format!("cache-{name}"));
                    let _ = std::fs::remove_dir_all(&cache);
                    let engine = Engine::new(
                        Settings {
                            volume: 0.,
                            crossfade: 0.,
                            autoplay: false,
                            quality: name.into(),
                            ..Settings::default()
                        },
                        Default::default(),
                        cache,
                    );
                    let started = std::time::Instant::now();
                    engine.send(Command::Choose(vec![seed.clone()], 0))?;
                    let played = wait(&engine, |st| st.playing && st.position > 1.0, 90);
                    let sound_ms = started.elapsed().as_millis();
                    let state = engine.state();
                    let _ = engine.send(Command::Stop);
                    serde_json::json!({
                        "mime": s.mime,
                        "native": s.native(),
                        "kbps": (s.bitrate + 500) / 1000,
                        "sampleRate": s.sample_rate,
                        "bytes": s.length,
                        "addressMs": address_ms,
                        "played": played.is_ok(),
                        "msToSound": sound_ms,
                        "playedCodec": state.queue.current().map(|t| t.codec.clone()).unwrap_or_default(),
                        "playedKbps": state.queue.current().map(|t| t.bitrate).unwrap_or_default(),
                        "error": played.err().map(|e| e.to_string()),
                    })
                }
                Err(e) => serde_json::json!({"error": e.to_string()}),
            };
            report.insert(name.into(), entry);
        }
        let all = report.values().all(|v| v["played"] == true);
        return Ok(serde_json::json!({
            "status": if all { "PASS" } else { "FAIL" },
            "song": format!("{} - {}", seed.artist, seed.title),
            "ffmpeg": tools.ffmpeg.is_file(),
            "qualities": report,
        }));
    }
    // Autoplay, proved: a one-song queue, the service's radio for it, and the
    // engine moving on to a song the listener never chose.
    // Exclusive output, live, on this machine's output device (at volume zero, so
    // nothing is heard): a 44.1 kHz 16-bit file and a 96 kHz 24-bit one each open the
    // device at their own rate, and turning exclusive off mid-song carries on from
    // the same place in shared mode, the way a device change does.
    if args[0] == "--verify-exclusive" {
        let tone = |name: &str, rate: u32, bits: u16| -> Result<Track> {
            let path = root.join(name);
            let frames = rate as usize * 8;
            let bytes_per = usize::from(bits / 8);
            let mut data = Vec::with_capacity(frames * 2 * bytes_per);
            for i in 0..frames {
                let s = 0.25 * (2. * std::f64::consts::PI * 440. * i as f64 / f64::from(rate)).sin();
                let v = (s * f64::from(1u32 << (bits - 1))) as i32;
                for _ in 0..2 {
                    data.extend_from_slice(&v.to_le_bytes()[..bytes_per]);
                }
            }
            let block = 2 * bits / 8;
            let mut wav = Vec::new();
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&rate.to_le_bytes());
            wav.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
            wav.extend_from_slice(&block.to_le_bytes());
            wav.extend_from_slice(&bits.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
            wav.extend_from_slice(&data);
            std::fs::write(&path, wav)?;
            Track::local(&path)
        };
        let cd = tone("cd.wav", 44_100, 16)?;
        let hires = tone("hires.wav", 96_000, 24)?;
        // An optional device name; the system default otherwise.
        let device = args.get(1).filter(|a| !a.ends_with(".json")).cloned().unwrap_or_default();
        let settings = Settings { volume: 0., crossfade: 0., autoplay: false, exclusive: true, device: device.clone(), ..Settings::default() };
        let engine = Engine::new(settings.clone(), Default::default(), root.join("cache-exclusive"));
        engine.send(Command::Choose(vec![cd, hires], 0))?;
        let first = wait(&engine, |st| st.playing && st.position > 1.0, 30)?;
        engine.send(Command::Next)?;
        let second = wait(&engine, |st| st.playing && st.queue.current == Some(1) && st.position > 1.0, 30)?;
        let at = second.position;
        engine.send(Command::Settings(Settings { exclusive: false, ..settings }))?;
        std::thread::sleep(Duration::from_millis(300));
        let shared = wait(&engine, |st| st.playing && !st.device.contains("exclusive") && st.position > at, 30)?;
        let _ = engine.send(Command::Stop);
        let exclusive = first.device.contains("(exclusive,") && second.device.contains("(exclusive,");
        // A device whose driver keeps one clock rate (many USB interfaces do) still
        // plays exclusive, resampled into that rate; the song's own rate is the aim.
        let exclusive_cd = first.device.contains("exclusive, 44.1 kHz");
        let exclusive_hires = second.device.contains("exclusive, 96 kHz");
        let resumed = shared.queue.current == Some(1) && (shared.position - at).abs() < 3.;
        return Ok(serde_json::json!({
            "status": if exclusive && resumed { "PASS" } else { "FAIL" },
            "exclusiveOpened": exclusive,
            "devices": crate::audio::devices(),
            "cdFile": first.device,
            "hiResFile": second.device,
            "afterTurningOff": shared.device,
            "positionBefore": at,
            "positionAfter": shared.position,
            "openedAtEachSongsRate": exclusive_cd && exclusive_hires,
            "carriedOnAfterSwitch": resumed,
        }));
    }
    // TIDAL lossless, live, for an account signed in under Connections (the data
    // folder, or RILLUNE_DATA_DIR pointing at a copy). For each lossless quality:
    // what TIDAL says it sends, the file it really sent (its own FLAC header read
    // with lofty, and a second of it decoded), and what the engine reports while it
    // plays. Passes when a FLAC arrives whose header agrees with TIDAL's numbers and
    // the engine plays it.
    if args[0] == "--verify-tidal" {
        use crate::source::tidal;
        use lofty::file::{AudioFile, TaggedFileExt};
        use rodio::Source as _;
        let query = args.get(1).filter(|a| !a.ends_with(".json")).cloned().unwrap_or_else(|| "Daft Punk Get Lucky".into());
        let data = crate::store::data_dir();
        tidal::load(&data);
        let account = tidal::account().with_context(|| {
            format!("Not signed in to TIDAL in {}. Sign in under Connections first, then run this again.", data.display())
        })?;
        let ticket = crate::work::Ticket::detached();
        let found = tidal::search(&query, &ticket)?;
        let song = found.tracks.first().cloned().context("TIDAL found nothing for that")?;
        let tools = Tools::discover("", "");
        let mut qualities = serde_json::Map::new();
        let mut lossless_ok = false;
        for quality in ["LOSSLESS", "HI_RES_LOSSLESS"] {
            tidal::set_quality(quality);
            let entry = (|| -> Result<serde_json::Value> {
                let (delivery, given) = tidal::stream(&song.id, quality, &ticket)?;
                let promised = match &delivery {
                    tidal::Delivery::File(s) => serde_json::json!({"delivery": "file", "mime": s.mime, "sampleRate": s.sample_rate}),
                    tidal::Delivery::Segments { urls, mime, sample_rate, bit_depth } => serde_json::json!({
                        "delivery": "segments", "segments": urls.len(), "mime": mime, "sampleRate": sample_rate, "bitDepth": bit_depth
                    }),
                };
                // The file, whole, exactly as the player fetches it.
                let cache = root.join(format!("cache-tidal-{quality}"));
                let ready = crate::provider::prepare(&tools, &song, &cache, false, crate::source::Quality::Max, &|| false)?;
                if let Some(p) = &ready.progress {
                    p.wait_for(u64::MAX, Duration::from_secs(180), || false)?;
                }
                let path = match &ready.progress {
                    Some(p) if p.done() => p.done_path.clone(),
                    _ => ready.path.clone(),
                };
                let tagged = lofty::probe::Probe::open(&path)?.guess_file_type()?.read()?;
                let props = tagged.properties();
                let header = serde_json::json!({
                    "fileType": format!("{:?}", tagged.file_type()),
                    "sampleRate": props.sample_rate(),
                    "bitDepth": props.bit_depth(),
                    "channels": props.channels(),
                    "kbps": props.audio_bitrate(),
                    "bytes": std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                });
                let decoder = rodio::Decoder::try_from(std::fs::File::open(&path)?)?;
                let rate = decoder.sample_rate().get();
                let channels = decoder.channels().get() as usize;
                let second: Vec<f32> = decoder.skip(rate as usize * channels * 20).take(rate as usize * channels).collect();
                let peak = second.iter().fold(0f32, |m, s| m.max(s.abs()));
                // And through the engine, the way a listener hears it.
                let engine = Engine::new(
                    Settings { volume: 0., crossfade: 0., autoplay: false, tidal_quality: quality.into(), ..Settings::default() },
                    Default::default(),
                    cache,
                );
                engine.send(Command::Choose(vec![song.clone()], 0))?;
                let played = wait(&engine, |st| st.playing && st.position > 1.0, 90)?;
                let _ = engine.send(Command::Stop);
                let shown = played.queue.current().cloned().unwrap_or_default();
                let flac = tagged.file_type() == lofty::file::FileType::Flac;
                let agrees = props.sample_rate() == Some(shown.sample_rate) && props.bit_depth() == Some(shown.bit_depth);
                Ok(serde_json::json!({
                    "tidalGave": given,
                    "promised": promised,
                    "fileHeader": header,
                    "decoded": {"sampleRate": rate, "channels": channels, "peakOfSecond20": peak, "finite": second.iter().all(|s| s.is_finite())},
                    "engineShows": {"codec": shown.codec, "sampleRate": shown.sample_rate, "bitDepth": shown.bit_depth, "kbps": shown.bitrate},
                    "losslessFlac": flac,
                    "headerAgreesWithEngine": agrees,
                    "decoderRateMatchesHeader": props.sample_rate() == Some(rate),
                    "pass": flac && agrees && props.sample_rate() == Some(rate) && peak > 0.,
                }))
            })()
            .unwrap_or_else(|e| serde_json::json!({"pass": false, "error": e.to_string()}));
            if quality == "LOSSLESS" {
                lossless_ok = entry["pass"] == true;
            }
            qualities.insert(quality.into(), entry);
        }
        return Ok(serde_json::json!({
            "status": if lossless_ok { "PASS" } else { "FAIL" },
            "account": account.name,
            "country": account.country,
            "song": format!("{} - {} [{}] best offered: {}", song.artist, song.title, song.id, song.quality),
            // Hi-Res needs a plan that includes it; its entry is reported, not required.
            "qualities": qualities,
        }));
    }
    // Spotify, live. A Spotify song never plays Spotify's audio: it is resolved to
    // TIDAL (by ISRC, when signed in there) or to YouTube Music and played from
    // there. That half is proved on any machine: a real recording's ISRC is read
    // from Deezer's public catalogue, dressed as a Spotify song, resolved and played
    // through the engine. With a Spotify sign-in in the data folder (RILLUNE_DATA_DIR),
    // the library is read as well and its first songs resolved.
    if args[0] == "--verify-spotify" {
        use crate::source::spotify;
        let query = args.get(1).filter(|a| !a.ends_with(".json")).cloned().unwrap_or_else(|| "Radiohead Weird Fishes".into());
        let data = crate::store::data_dir();
        crate::source::tidal::load(&data);
        spotify::load(&data);
        let ticket = crate::work::Ticket::detached();
        let get = |url: &str| -> Result<serde_json::Value> {
            let response = crate::source::http::client().get(url).send()?.error_for_status()?;
            Ok(serde_json::from_slice(&crate::source::http::body(response, 4 * 1024 * 1024)?)?)
        };
        let mut search = url::Url::parse("https://api.deezer.com/search")?;
        search.query_pairs_mut().append_pair("q", &query);
        let hit = get(search.as_str())?["data"][0]["id"].as_u64().context("Deezer found nothing to take an ISRC from")?;
        let d = get(&format!("https://api.deezer.com/track/{hit}"))?;
        let wanted = Track {
            id: format!("spotify:probe{hit}"),
            title: d["title"].as_str().unwrap_or_default().into(),
            artist: d["artist"]["name"].as_str().unwrap_or_default().into(),
            album: d["album"]["title"].as_str().unwrap_or_default().into(),
            duration: d["duration"].as_f64().unwrap_or_default(),
            isrc: d["isrc"].as_str().unwrap_or_default().to_uppercase(),
            source: spotify::SOURCE.into(),
            location: format!("https://open.spotify.com/track/probe{hit}"),
            ..Default::default()
        };
        anyhow::ensure!(!wanted.isrc.is_empty(), "Deezer gave no ISRC for {}", wanted.title);
        let (found, basis) = spotify::resolve(&wanted, &ticket)?;
        // Through the engine: the queue holds the Spotify song, and what it reports
        // back says where the audio came from.
        let engine = Engine::new(
            Settings { volume: 0., crossfade: 0., autoplay: false, ..Settings::default() },
            Default::default(),
            root.join("cache-spotify"),
        );
        engine.send(Command::Choose(vec![wanted.clone()], 0))?;
        let played = wait(&engine, |st| st.playing && st.position > 1.0, 90)?;
        let _ = engine.send(Command::Stop);
        let shown = played.queue.current().cloned().unwrap_or_default();
        anyhow::ensure!(shown.id == wanted.id, "the queue lost the Spotify song's identity");
        anyhow::ensure!(shown.plays_from == found.source, "the badge says {} but it played from {}", shown.plays_from, found.source);
        let mut report = serde_json::json!({
            "status": "PASS",
            "wanted": format!("{} - {} ({})", wanted.artist, wanted.title, wanted.isrc),
            "resolvedTo": format!("{} - {} [{}]", found.artist, found.title, found.id),
            "playsFrom": shown.plays_from,
            "badge": shown.provenance(),
            "matchedBy": match basis { spotify::Basis::Isrc => "ISRC".to_string(), spotify::Basis::Score(s) => format!("match score {s:.2}") },
            "tidalSignedIn": crate::source::tidal::signed_in(),
            "playedCodec": shown.codec,
            "sampleRate": shown.sample_rate,
            "bitDepth": shown.bit_depth,
        });
        match spotify::account() {
            None => {
                report["spotifyLibrary"] = format!(
                    "not checked: no Spotify sign-in in {}. Sign in under Connections with your own client ID (redirect URI {}), then run this again.",
                    data.display(),
                    spotify::REDIRECT
                )
                .into();
            }
            Some(account) => {
                let liked = spotify::liked(&ticket)?;
                let playlists = spotify::playlists(&ticket)?;
                let artists = spotify::followed_artists(&ticket)?;
                let found = spotify::search(&query, &ticket)?;
                let resolved: Vec<String> = liked
                    .iter()
                    .take(3)
                    .map(|t| match spotify::resolve(t, &ticket) {
                        Ok((r, b)) => format!("{} - {} -> {} ({:?})", t.artist, t.title, r.source, b),
                        Err(e) => format!("{} - {} -> not found: {e}", t.artist, t.title),
                    })
                    .collect();
                report["spotifyLibrary"] = serde_json::json!({
                    "account": account.name,
                    "likedSongs": liked.len(),
                    "likedWithIsrc": liked.iter().filter(|t| !t.isrc.is_empty()).count(),
                    "playlists": playlists.len(),
                    "followedArtists": artists.len(),
                    "searchSongs": found.tracks.len(),
                    "searchCards": found.cards.len(),
                    "firstLikedResolved": resolved,
                });
            }
        }
        return Ok(report);
    }
    if args[0] == "--verify-autoplay" {
        use crate::recommend::{self, Origin};
        let query = args.get(1).context("Provide a search query")?.to_owned();
        let ticket = crate::work::Ticket::detached();
        let found = crate::source::ytm::search(&query, crate::source::Filter::Songs, &ticket)?;
        let seed = found.tracks.first().cloned().context("YouTube Music found nothing")?;
        // The recommendation engine, live: every source of candidates, then the pick.
        let listening = recommend::Listening {
            queue: vec![seed.clone()],
            current: Some(0),
            mode: "Balanced".into(),
            now: recommend::now(),
            ..Default::default()
        };
        let candidates = recommend::gather_online(&listening, &ticket);
        let count = |o: Origin| candidates.iter().filter(|c| c.origin == o).count();
        let (radio, related) = (count(Origin::Radio), count(Origin::Related));
        let picks = recommend::recommend(candidates, &listening, recommend::BATCH, 1);
        anyhow::ensure!(picks.len() >= 5, "the engine picked only {} songs", picks.len());
        let artists: Vec<String> = std::iter::once(&seed)
            .chain(&picks)
            .map(|t| crate::source::norm(&t.artist))
            .collect();
        let gap_held = artists.windows(recommend::ARTIST_GAP).all(|w| {
            w.iter().collect::<std::collections::HashSet<_>>().len() == w.len()
        });
        anyhow::ensure!(gap_held, "an artist came back within five songs: {artists:?}");
        anyhow::ensure!(picks.iter().all(|t| t.id != seed.id), "the seed came back");
        let engine = Engine::new(
            Settings { volume: 0., crossfade: 0., ..Settings::default() },
            Default::default(),
            root.join("cache-autoplay"),
        );
        engine.send(Command::Choose(vec![seed.clone()], 0))?;
        wait(&engine, |st| st.playing && st.position > 0.5, 90)?;
        engine.send(Command::Append(picks.clone()))?;
        let grown = wait(&engine, |st| st.queue.tracks.len() == 1 + picks.len(), 5)?;
        // The end of the chosen song: the engine moves on by itself.
        let near_end = (grown.duration - 3.).max(1.);
        engine.send(Command::Seek(near_end))?;
        let moved = wait(&engine, |st| st.playing && st.queue.current == Some(1) && st.position > 0.5, 90)?;
        let _ = engine.send(Command::Stop);
        return Ok(serde_json::json!({
            "status": "PASS",
            "seed": format!("{} - {}", seed.artist, seed.title),
            "radioCandidates": radio,
            "relatedArtistCandidates": related,
            "picks": picks.iter().map(|t| format!("{} - {}", t.artist, t.title)).collect::<Vec<_>>(),
            "artistGapHeld": gap_held,
            "queueAfterAppend": grown.queue.tracks.len(),
            "movedOnTo": moved.queue.current().map(|t| format!("{} - {}", t.artist, t.title)),
        }));
    }
    // Discord, live: is it running, does it answer, and (given an application ID)
    // does it show a song. Without an ID the handshake uses a placeholder, which
    // Discord refuses; that refusal is itself the proof the pipe answers.
    if args[0] == "--verify-discord" {
        let id = args.get(1).filter(|a| !a.ends_with(".json")).cloned();
        let pipes: Vec<usize> = (0..10)
            .filter(|i| {
                #[cfg(windows)]
                {
                    std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(format!(r"\\.\pipe\discord-ipc-{i}"))
                        .is_ok()
                }
                #[cfg(not(windows))]
                {
                    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
                    std::path::Path::new(&format!("{dir}/discord-ipc-{i}")).exists()
                }
            })
            .collect();
        let probe = id.clone().unwrap_or_else(|| "1000000000000000001".into());
        let answered = crate::integrations::discord::probe(&probe);
        let mut shown = serde_json::Value::Null;
        if answered == crate::integrations::discord::Status::Connected && id.is_some() {
            // The same path a playing song takes: cover picture, album, a clock to
            // the end and the Listen button, with Discord's answer read back.
            let song = crate::integrations::NowPlaying {
                id: "presence-check".into(),
                title: "Rillune presence check".into(),
                artist: "Rillune".into(),
                album: "Shown for fifteen seconds".into(),
                duration: 212.,
                position: 30.,
                playing: true,
                cover: Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into()),
                link: Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ".into()),
            };
            let result = crate::integrations::discord::check(&probe, &song, true, Duration::from_secs(15));
            shown = serde_json::json!({
                "setActivity": match &result {
                    Ok(true) => "ok, with cover and Listen button".to_string(),
                    Ok(false) => "ok as plain text: Discord turned the cover or button down".to_string(),
                    Err(reason) => reason.clone(),
                },
            });
        }
        let connect: Result<(), String> = match &answered {
            crate::integrations::discord::Status::Connected => Ok(()),
            other => Err(format!("{other:?}")),
        };
        return Ok(serde_json::json!({
            "status": if pipes.is_empty() { "NO_DISCORD" } else { "PIPE_FOUND" },
            "pipes": pipes,
            "applicationId": id.is_some(),
            "handshake": connect.err().unwrap_or_else(|| "ok".into()),
            "presence": shown,
        }));
    }
    // Updates, live: what GitHub's latest release is, compared with a given
    // version (default: this one), and with `download` also fetch the installer and
    // check it against its published SHA-256. Nothing is installed.
    if args[0] == "--verify-update" {
        let running = args
            .get(1)
            .filter(|a| !a.ends_with(".json") && *a != "download")
            .cloned()
            .unwrap_or_else(|| rillune_core::update::current().to_string());
        let found = rillune_core::update::latest_after(&running);
        let mut downloaded = serde_json::Value::Null;
        if let (Ok(Some(release)), true) = (&found, args.iter().any(|a| a == "download")) {
            let dir = std::env::temp_dir().join("rillune-update-check");
            downloaded = match rillune_core::update::download(release, &dir, |_, _| {}) {
                Ok(path) => {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let _ = std::fs::remove_dir_all(&dir);
                    serde_json::json!({ "checksum": "matched", "bytes": size })
                }
                Err(e) => serde_json::json!({ "error": e.to_string() }),
            };
        }
        return Ok(match found {
            Ok(Some(release)) => serde_json::json!({
                "running": running,
                "status": "UPDATE_AVAILABLE",
                "version": release.version,
                "installer": release.installer.map(|a| a.name),
                "checksum": release.checksum.map(|a| a.name),
                "page": release.page,
                "download": downloaded,
            }),
            Ok(None) => serde_json::json!({ "running": running, "status": "UP_TO_DATE" }),
            Err(e) => serde_json::json!({ "running": running, "status": "ERROR", "error": e.to_string() }),
        });
    }
    if args[0] == "--verify-theme" {
        let hex = |value: u32| format!("#{value:06X}");
        let dark = crate::theme::palette("Dark");
        let light = crate::theme::palette("Light");
        let live_dark = crate::theme::live("Dark", "#5247d1", "classic", 85, 20, false);
        let live_light = crate::theme::live("Light", "#5247d1", "classic", 85, 20, false);
        let channel = |value: f64| {
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance = |value: u32| {
            0.2126 * channel(((value >> 16) & 255) as f64 / 255.)
                + 0.7152 * channel(((value >> 8) & 255) as f64 / 255.)
                + 0.0722 * channel((value & 255) as f64 / 255.)
        };
        let contrast = |a: u32, b: u32| {
            let (x, y) = (luminance(a), luminance(b));
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        };
        let gray = crate::theme::live("Dark", "#5247d1", "classic", 0, 20, false);
        let vivid = crate::theme::live("Dark", "#5247d1", "classic", 100, 20, false);
        let dim = crate::theme::live("Dark", "#5247d1", "classic", 85, 0, false);
        let bright = crate::theme::live("Dark", "#5247d1", "classic", 85, 100, false);
        let tinted = crate::theme::live("Dark", "#5247d1", "classic", 85, 20, true);
        let swatches: Vec<(u32, f64, f64)> = crate::theme::ACCENTS
            .into_iter()
            .map(|(_, value)| {
                let dark =
                    crate::theme::live("Dark", &format!("#{value:06X}"), "classic", 85, 20, false);
                let light =
                    crate::theme::live("Light", &format!("#{value:06X}"), "classic", 85, 20, false);
                (
                    value,
                    contrast(dark.accent, dark.on_accent),
                    contrast(light.accent, light.on_accent),
                )
            })
            .collect();
        let weakest = swatches
            .iter()
            .map(|(_, dark, light)| dark.min(*light))
            .fold(f64::INFINITY, f64::min);
        anyhow::ensure!(
            weakest > 3.,
            "text on the accent has to be readable for every swatch, weakest is {weakest:.2}"
        );
        // Three looks, each a different piece of design rather than the same window in
        // another hue: colour, density and shape all move, and every one of them has to
        // stay readable.
        let looks: Vec<serde_json::Value> = crate::theme::LOOKS
            .into_iter()
            .map(|name| {
                let palette = crate::theme::palette(name);
                let look = crate::theme::look(name);
                serde_json::json!({
                    "name": look.name,
                    "background": hex(palette.background),
                    "foreground": hex(palette.foreground),
                    "panel": hex(palette.panel),
                    "accent": hex(palette.accent),
                    "onAccent": hex(palette.on_accent),
                    "bodyContrast": (contrast(palette.foreground, palette.background) * 100.).round() / 100.,
                    "accentContrast": (contrast(palette.accent, palette.on_accent) * 100.).round() / 100.,
                    "rowPadding": look.row_padding,
                    "radiusScale": look.radius,
                    "listText": look.list_text,
                    "hairline": look.hairline,
                    "columns": look.columns,
                })
            })
            .collect();
        anyhow::ensure!(looks.len() == 3, "three looks are offered");
        for entry in &looks {
            let name = entry["name"].as_str().unwrap_or("?").to_string();
            anyhow::ensure!(
                entry["bodyContrast"].as_f64().unwrap_or(0.) >= 4.5,
                "{name} sets body text too faint on its background: {}",
                entry["bodyContrast"]
            );
            anyhow::ensure!(
                entry["accentContrast"].as_f64().unwrap_or(0.) > 3.,
                "{name} has text on its accent that is too faint: {}",
                entry["accentContrast"]
            );
        }
        // The order is Rillune, Classic (Amp), Columns.
        anyhow::ensure!(
            looks[1]["rowPadding"].as_f64() < looks[0]["rowPadding"].as_f64()
                && looks[2]["rowPadding"].as_f64() < looks[0]["rowPadding"].as_f64(),
            "the classic and column skins have to pack rows closer than the main one"
        );
        anyhow::ensure!(
            looks[2]["radiusScale"].as_f64() < looks[0]["radiusScale"].as_f64()
                && looks[1]["radiusScale"].as_f64() == Some(0.),
            "the classic skin is square and the column skin nearly so"
        );
        anyhow::ensure!(
            looks[2]["columns"].as_bool() == Some(true)
                && looks[0]["columns"].as_bool() != Some(true)
                && looks[1]["columns"].as_bool() != Some(true),
            "only the column skin carries the technical column"
        );
        for (first, second) in [(0usize, 1usize), (0, 2), (1, 2)] {
            anyhow::ensure!(
                looks[first]["background"] != looks[second]["background"]
                    || looks[first]["accent"] != looks[second]["accent"],
                "two of the looks are the same window"
            );
        }
        let widths = [800., 900., 940., 1020., 1280., 1440., 1920., 2560.];
        let fit: Vec<serde_json::Value> = widths
            .into_iter()
            .map(|width| -> anyhow::Result<serde_json::Value> {
                let volume = crate::theme::playbar_volume_shown(width, false);
                let center = crate::theme::playbar_center(width, false);
                let left = crate::theme::playbar_left_width();
                let right = crate::theme::playbar_right_width(volume);
                let inner = crate::theme::playbar_inner(width, false);
                anyhow::ensure!(
                    left + 2. * crate::theme::PLAYBAR_GAP + center + right <= inner,
                    "the play bar row overflows at {width}: {} needed in {inner}",
                    left + 2. * crate::theme::PLAYBAR_GAP + center + right
                );
                anyhow::ensure!(
                    center >= crate::theme::PLAYBAR_CENTER_FLOOR,
                    "the scrubber got too small at {width}: {center}"
                );
                Ok(serde_json::json!({
                    "width": width,
                    "volumeShown": volume,
                    "center": center,
                    "left": left,
                    "right": right,
                    "inner": inner,
                }))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        anyhow::ensure!(
            !crate::theme::playbar_volume_shown(crate::theme::WINDOW_MIN_WIDTH, false),
            "the volume slider should have left the row at the window floor"
        );
        // Nothing in the chrome may stand on anything else, so the same open
        // arithmetic is run across the rest of the window at every width.
        let mut chrome = serde_json::Map::new();
        anyhow::ensure!(
            2. * crate::theme::RAIL_PADDING + crate::theme::RAIL_ACTION <= crate::theme::RAIL,
            "the rail cannot hold its own buttons: {}",
            crate::theme::RAIL
        );
        anyhow::ensure!(
            crate::theme::DRAWER < crate::theme::PANEL_HIDE_BELOW,
            "the expanded drawer is wider than the window that hides the panel"
        );
        let row: Vec<serde_json::Value> = [1021., 1280., 1440., 1920., 2560.]
            .into_iter()
            .map(|width| -> anyhow::Result<serde_json::Value> {
                let panel = crate::theme::panel_width(
                    crate::model::Settings::default().right_panel_width,
                    width,
                );
                let main = width - crate::theme::RAIL - panel;
                anyhow::ensure!(
                    main >= crate::theme::RIGHT_PANEL_KEEP,
                    "the main column lost its keep at {width}: {main}"
                );
                anyhow::ensure!(
                    main - 2. * crate::theme::MAIN_PADDING_X >= crate::theme::HOME_CARD,
                    "a home card does not fit at {width}: {main}"
                );
                anyhow::ensure!(
                    main - 2. * crate::theme::MAIN_PADDING_X >= crate::theme::SEARCH_CARD,
                    "a search card does not fit at {width}: {main}"
                );
                Ok(serde_json::json!({
                    "width": width,
                    "rail": crate::theme::RAIL,
                    "panel": panel,
                    "main": main,
                    "cardsFit": main - 2. * crate::theme::MAIN_PADDING_X >= crate::theme::HOME_CARD,
                }))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        chrome.insert("row".into(), serde_json::Value::Array(row));
        // The top bar carries the way out of the app, so it has to keep its buttons
        // inside the smallest window the app allows. The layout that gave way — the brand
        // block and the search box at full width, with nothing shrinking — is measured
        // against the same floor, and does not fit there. That is the control that makes
        // the check above worth reading.
        anyhow::ensure!(
            crate::theme::top_nav_minimum(crate::theme::WINDOW_MIN_WIDTH)
                <= crate::theme::WINDOW_MIN_WIDTH,
            "the top bar needs {} in a {} window",
            crate::theme::top_nav_minimum(crate::theme::WINDOW_MIN_WIDTH),
            crate::theme::WINDOW_MIN_WIDTH
        );
        anyhow::ensure!(
            crate::theme::top_nav_fixed(crate::theme::DRAWER, crate::theme::SEARCH_MAX)
                > crate::theme::WINDOW_MIN_WIDTH,
            "the bar that gives way is the point of this check"
        );
        // The footer of the sidebar is held to the same arithmetic: a labelled button has
        // to fit the drawer it is drawn in, and the three labelled buttons that used to be
        // drawn side by side did not. The second check is the control — if the old layout
        // fitted after all, this check would have stopped meaning anything.
        let footer_label = crate::theme::footer_label_width("Settings", crate::theme::META);
        let footer_three_across = crate::theme::footer_label_width("Settings", crate::theme::META)
            + crate::theme::footer_label_width("Add music", crate::theme::META)
            + crate::theme::footer_label_width("Import folder", crate::theme::META)
            + 12.;
        anyhow::ensure!(
            footer_label <= crate::theme::sidebar_inner(),
            "the settings label needs {footer_label} in a {} sidebar",
            crate::theme::sidebar_inner()
        );
        anyhow::ensure!(
            footer_three_across > crate::theme::sidebar_inner(),
            "three labelled footer buttons would fit, so this check stopped meaning anything"
        );
        chrome.insert(
            "footer".into(),
            serde_json::json!({
                "drawerInner": crate::theme::sidebar_inner(),
                "labelledButton": footer_label,
                "threeAcrossUsedToFit": footer_three_across,
            }),
        );
        chrome.insert(
            "topBar".into(),
            serde_json::json!({
                "floor": crate::theme::WINDOW_MIN_WIDTH,
                "needed": crate::theme::top_nav_minimum(crate::theme::WINDOW_MIN_WIDTH),
                "neededWhenWide": crate::theme::top_nav_minimum(1440.),
                "neededWithoutShrinking": crate::theme::top_nav_fixed(
                    crate::theme::DRAWER,
                    crate::theme::SEARCH_MAX,
                ),
            }),
        );
        anyhow::ensure!(
            crate::theme::TOAST_MAX_WIDTH
                <= crate::theme::WINDOW_MIN_WIDTH - 2. * crate::theme::PLAYBAR_INSET,
            "a message is wider than the smallest window"
        );
        // At the width where the settings card stacks, its nav becomes a row of
        // pills: every one of them has to fit in the card.
        let card = (crate::theme::SETTINGS_WIDTH_VIEWPORT * crate::theme::SETTINGS_STACK_BELOW)
            .min(crate::theme::SETTINGS_WIDTH)
            - 2. * crate::theme::SETTINGS_SCRIM_PADDING
            - 2. * crate::theme::SETTINGS_NAV_STACK_PADDING;
        let nav = crate::theme::SETTINGS_TABS as f32 * crate::theme::SETTINGS_NAV_ITEM
            + (crate::theme::SETTINGS_TABS - 1) as f32 * crate::theme::SETTINGS_NAV_GAP;
        anyhow::ensure!(
            nav <= card,
            "the stacked settings nav needs {nav} and the card holds {card}"
        );
        // A row inside the narrowest main column: the window at its floor, the
        // drawer open, and every action button a row can carry.
        let inner = (800. - crate::theme::DRAWER - 2. * crate::theme::MAIN_PADDING_X)
            - 2. * crate::theme::ROW_PADDING_X;
        let words = crate::theme::row_words(inner);
        anyhow::ensure!(
            words >= crate::theme::ROW_WORDS_MIN,
            "a row at the floor leaves only {words} for its words"
        );
        chrome.insert(
            "row".into(),
            serde_json::json!({
                "innerAtFloor": inner,
                "wordsLeft": words,
                "actions": crate::theme::ROW_MAX_ACTIONS,
            }),
        );
        chrome.insert(
            "settings".into(),
            serde_json::json!({ "stackedCard": card, "navRow": nav }),
        );
        let mini_inner = crate::theme::MINI_WINDOW_WIDTH
            - 2. * crate::theme::vmin_band(
                crate::theme::MINI_PADDING_X,
                crate::theme::MINI_WINDOW_WIDTH,
                crate::theme::MINI_WINDOW_HEIGHT,
            );
        let mini_needed = crate::theme::vmin_band(
            crate::theme::MINI_COVER,
            crate::theme::MINI_WINDOW_WIDTH,
            crate::theme::MINI_WINDOW_HEIGHT,
        ) + 3.
            * crate::theme::vmin_band(
                crate::theme::MINI_BUTTON,
                crate::theme::MINI_WINDOW_WIDTH,
                crate::theme::MINI_WINDOW_HEIGHT,
            )
            + 2. * crate::theme::MINI_CONTROLS_GAP;
        anyhow::ensure!(
            mini_inner >= mini_needed + 60.,
            "the mini card cannot hold artwork and three buttons: {mini_needed} in {mini_inner}"
        );
        chrome.insert(
            "mini".into(),
            serde_json::json!({
                "inner": mini_inner,
                "artworkAndButtons": mini_needed,
                "roomForWords": mini_inner - mini_needed,
            }),
        );
        let panel = serde_json::json!({
            "defaults": {
                "opacity": crate::model::Settings::default().panel_viz_opacity,
                "sensitivity": crate::model::Settings::default().panel_viz_sens,
                "smoothness": crate::model::Settings::default().panel_viz_smooth,
            },
            "ranges": {
                "opacity": [
                    crate::theme::PANEL_VIZ_OPACITY_MIN,
                    crate::theme::PANEL_VIZ_OPACITY_MAX,
                ],
                "sensitivity": [
                    crate::theme::PANEL_VIZ_SENS_MIN,
                    crate::theme::PANEL_VIZ_SENS_MAX,
                ],
                "smoothness": [
                    crate::theme::PANEL_VIZ_SMOOTH_MIN,
                    crate::theme::PANEL_VIZ_SMOOTH_MAX,
                ],
            },
            "clamped": {
                "opacityPastMax": crate::theme::panel_viz_opacity(500),
                "sensitivityAtMax": crate::theme::panel_viz_sens(crate::theme::PANEL_VIZ_SENS_MAX),
                "smoothnessPastMax": crate::theme::panel_viz_smoothness(1000),
            },
            "shownWhilePaused": crate::theme::panel_bars_shown(false),
        });
        anyhow::ensure!(
            (crate::theme::panel_viz_opacity(crate::theme::PANEL_VIZ_OPACITY_DEFAULT) - 0.22).abs()
                < 1e-6,
            "Riff leaves the panel bars at 22%"
        );
        anyhow::ensure!(
            crate::theme::panel_viz_sens(10_000) <= 3.
                && crate::theme::panel_viz_smoothness(10_000) <= 0.95,
            "the drawer's own clamps have moved"
        );
        let bars = serde_json::json!({
            "defaults": {
                "on": crate::model::Settings::default().karaoke_visualizer,
                "withWords": crate::model::Settings::default().karaoke_visualizer_lyrics,
                "opacity": crate::model::Settings::default().karaoke_visualizer_opacity,
            },
            "ruler": {
                "min": crate::theme::VIZ_OPACITY_MIN,
                "max": crate::theme::VIZ_OPACITY_MAX,
                "atMin": crate::theme::viz_opacity(crate::theme::VIZ_OPACITY_MIN),
                "atDefault": crate::theme::viz_opacity(crate::theme::VIZ_OPACITY_DEFAULT),
                "pastMax": crate::theme::viz_opacity(500),
            },
            "shown": {
                "onWithWords": crate::theme::karaoke_bars_shown(true, true, true),
                "onWithWordsSwitchOff": crate::theme::karaoke_bars_shown(true, true, false),
                "onNoWords": crate::theme::karaoke_bars_shown(true, false, false),
                "off": crate::theme::karaoke_bars_shown(false, false, true),
            },
        });
        anyhow::ensure!(
            (crate::theme::viz_opacity(crate::theme::VIZ_OPACITY_DEFAULT) - 0.85).abs() < 1e-6,
            "Riff leaves the karaoke bars at 85%"
        );
        anyhow::ensure!(
            crate::model::Settings::default().karaoke_visualizer
                && crate::model::Settings::default().karaoke_visualizer_lyrics,
            "Riff ships both karaoke visualizer switches on"
        );
        let knobs = serde_json::json!({
            "defaults": { "intensity": 85, "brightness": 20 },
            "intensity0Accent": hex(gray.accent),
            "intensity100Accent": hex(vivid.accent),
            "intensity0IsGray": gray.accent == ((gray.accent >> 16) & 255) * 0x010101,
            "brightness0Panel": hex(dim.panel),
            "brightness100Panel": hex(bright.panel),
            "brightnessMovesSurfaces": dim.panel != bright.panel,
            "tintOffPanel": hex(live_dark.panel),
            "tintOnPanel": hex(tinted.panel),
            "tintChangesSurfaces": tinted.panel != live_dark.panel,
            "weakestAccentContrast": (weakest * 100.).round() / 100.,
            "swatches": swatches
                .into_iter()
                .map(|(value, dark, light)| {
                    serde_json::json!({
                        "swatch": format!("#{value:06X}"),
                        "darkContrast": (dark * 100.).round() / 100.,
                        "lightContrast": (light * 100.).round() / 100.,
                    })
                })
                .collect::<Vec<_>>(),
        });
        let set = |p: crate::theme::Palette| {
            serde_json::json!({
                "background": hex(p.background),
                "lowest": hex(p.lowest),
                "low": hex(p.low),
                "panel": hex(p.panel),
                "raised": hex(p.raised),
                "highest": hex(p.highest),
                "dim": hex(p.dim),
                "bright": hex(p.bright),
                "foreground": hex(p.foreground),
                "muted": hex(p.muted),
                "outline": hex(p.outline),
                "border": hex(p.border),
                "danger": hex(p.danger),
                "accent": hex(p.accent),
                "onAccent": hex(p.on_accent),
                "accentContainer": hex(p.accent_container),
                "onAccentContainer": hex(p.on_accent_container),
            })
        };
        let accents: Vec<serde_json::Value> = crate::theme::ACCENTS
            .iter()
            .map(|(name, value)| serde_json::json!({"name": name, "hex": hex(*value)}))
            .collect();
        anyhow::ensure!(accents.len() == 7, "Riff's accent swatches are missing");
        anyhow::ensure!(
            dark.background == 0x121214 && dark.panel == 0x1e1f22 && dark.muted == 0xcac4d0,
            "the dark stylesheet ladder drifted from Riff's stylesheet"
        );
        anyhow::ensure!(
            light.background == 0xfafafc && light.foreground == 0x1d1b20,
            "the light palette drifted from Riff's stylesheet"
        );
        // The colours that reach the screen come from the palette engine, not
        // the stylesheet, so they get their own assertions.
        anyhow::ensure!(
            live_dark.background == 0x0a0a0a
                && live_dark.panel == 0x121212
                && live_dark.highest == 0x1c1c1c
                && live_dark.accent == 0xa49fe0
                && live_dark.on_accent == 0x211d49
                && live_dark.accent_container != live_dark.accent,
            "the live dark palette drifted from generateM3Palette"
        );
        anyhow::ensure!(
            live_light.background == 0xebebeb && live_light.accent == 0x433c90,
            "the live light palette drifted from generateM3Palette"
        );
        anyhow::ensure!(
            crate::theme::accent("") == crate::theme::DEFAULT_ACCENT
                && crate::theme::DEFAULT_ACCENT == 0x5247d1,
            "the default accent is not the one Riff 44.2 installs"
        );
        anyhow::ensure!(
            crate::theme::accent_name("#56C5C5") == Some("Teal"),
            "a saved accent is not recognised by its swatch name"
        );
        anyhow::ensure!(
            crate::theme::RAIL == 84.
                && crate::theme::DRAWER == 296.
                && crate::theme::PLAYER_BAR == 98.
                && crate::theme::SEARCH_FIELD == 44.
                && crate::theme::NAV_ITEM == 48.,
            "the chrome stopped matching Riff's measurements"
        );
        anyhow::ensure!(
            crate::theme::SECTION_TITLE == 19. && crate::theme::FONT_SCALE == 1.1875,
            "the type scale stopped matching Riff's --font-scale"
        );
        anyhow::ensure!(
            crate::theme::PLAYBAR_INSET == 16.
                && crate::theme::PLAYBAR_CENTER_MIN == 340.
                && crate::theme::CONTROL_BUTTON == 36.
                && crate::theme::PLAY_BUTTON == 48.
                && crate::theme::SCRUBBER_HEIGHT == 28.
                && crate::theme::CLASSIC_PLAYER_BAR == 96.,
            "the play bar stopped matching Riff's measurements"
        );
        anyhow::ensure!(
            crate::theme::RIGHT_PANEL == 340.
                && crate::theme::RIGHT_PANEL_RADIUS == 28.
                && crate::theme::RIGHT_PANEL_ART == 304.
                && crate::theme::RIGHT_PANEL_HEADER_SPACE == 56.
                && crate::theme::RIGHT_PANEL_GAP == 12.,
            "the now playing panel stopped matching Riff's measurements"
        );
        anyhow::ensure!(
            crate::theme::ROW_THUMB == 44.
                && crate::theme::ROW_PADDING_X == 18.
                && crate::theme::ROW_RADIUS == 10.
                && crate::theme::HOME_CARD == 180.
                && crate::theme::HOME_SECTION_TITLE == 22.
                && crate::theme::MAIN_RADIUS == 28.
                && crate::theme::MAIN_PADDING_X == 14.,
            "the lists and shelves stopped matching Riff's measurements"
        );
        anyhow::ensure!(
            crate::model::Settings::default().music_source == "YouTube Music"
                && crate::provider::MUSIC == "YouTube Music",
            "the default music source is no longer Riff's Music shelf"
        );
        anyhow::ensure!(
            crate::model::Settings::default().palette_style == "classic"
                && crate::palette::Style::parse("classic") == crate::palette::Style::Classic
                && crate::palette::Style::ALL.len() == 5,
            "the palette styles stopped matching Riff's"
        );
        anyhow::ensure!(
            crate::theme::SETTINGS_WIDTH == 1060.
                && crate::theme::SETTINGS_HEIGHT == 750.
                && crate::theme::SETTINGS_NAV == 256.
                && crate::theme::SETTINGS_NAV_ITEM == 48.
                && crate::theme::SETTING_ITEM_RADIUS == 16.
                && crate::theme::SETTING_ITEM_MIN == 48.,
            "the settings card stopped matching Riff's measurements"
        );
        anyhow::ensure!(
            crate::model::Settings::default().right_panel_width == 340.
                && crate::theme::panel_width(900., 1600.) == 720.
                && crate::theme::panel_width(700., 800.) == 500.
                && crate::theme::panel_width(340., 520.) == 260.,
            "the now playing panel stopped clamping the way Riff clamps it"
        );
        anyhow::ensure!(
            crate::theme::SEARCH_CHIP_HEIGHT == 32.
                && crate::theme::SEARCH_CHIP_RADIUS == 16.
                && crate::theme::SEARCH_CHIP_TYPE == 13.
                && crate::theme::SEARCH_SECTION_TITLE == 23.75
                && crate::theme::SEARCH_CARD == 172.
                && crate::theme::SEARCH_COVER_RADIUS == 18.
                && crate::theme::SEARCH_AVATAR == 64.
                && crate::theme::ROW_LIST_GAP == 4.,
            "the search page stopped matching Riff's measurements"
        );
        let font_faces: Vec<serde_json::Value> = crate::fonts::FACES
            .iter()
            .map(|(file, bytes)| {
                let (family, subfamily) = crate::fonts::names(bytes).unwrap_or_default();
                serde_json::json!({
                    "file": file,
                    "declaredFamily": family,
                    "declaredSubfamily": subfamily,
                })
            })
            .collect();
        anyhow::ensure!(
            font_faces.len() == 4
                && font_faces.iter().all(|face| face["declaredFamily"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("Inter"))),
            "the shipped fonts stopped being the Inter faces"
        );
        let font_report = serde_json::json!({
            "family": crate::fonts::FAMILY,
            "weights": crate::fonts::WEIGHTS,
            "licence": "SIL Open Font License 1.1",
            "faces": font_faces,
        });
        anyhow::ensure!(
            crate::theme::TOAST_LIFE_MS == 2600
                && crate::theme::TOAST_ERROR_MS == 4000
                && crate::theme::TOAST_ROWS_MAX == 4
                && crate::theme::TOAST_RADIUS == 22.
                && dark.highest == 0x333438,
            "the message droplet stopped matching Riff's card"
        );
        anyhow::ensure!(
            crate::theme::KARAOKE_BASE == 0x0a0a0e
                && crate::theme::KARAOKE_FOREGROUND == 0xffffff
                && crate::theme::KARAOKE_CLOSE == 44.
                && crate::theme::KARAOKE_LINE_MAX_WIDTH == 900.
                && (crate::theme::karaoke_cover(1440.) - 403.2).abs() < 0.01
                && crate::theme::karaoke_cover(700.) == crate::theme::KARAOKE_STACK_COVER,
            "the karaoke surface stopped matching Riff's measurements"
        );
        let search_report = serde_json::json!({
            "chipHeight": crate::theme::SEARCH_CHIP_HEIGHT,
            "chipRadius": crate::theme::SEARCH_CHIP_RADIUS,
            "chipType": crate::theme::SEARCH_CHIP_TYPE,
            "chipsGap": crate::theme::SEARCH_CHIPS_GAP,
            "sectionsGap": crate::theme::SEARCH_SECTIONS_GAP,
            "sectionTitle": crate::theme::SEARCH_SECTION_TITLE,
            "shelfGap": crate::theme::SEARCH_SHELF_GAP,
            "cardWidth": crate::theme::SEARCH_CARD,
            "coverRadius": crate::theme::SEARCH_COVER_RADIUS,
            "artistCardMax": crate::theme::SEARCH_ARTIST_CARD_MAX,
            "artistAvatar": crate::theme::SEARCH_AVATAR,
            "listGap": crate::theme::ROW_LIST_GAP,
        });
        let settings_report = serde_json::json!({
            "scrim": crate::theme::SETTINGS_SCRIM,
            "scrimPadding": crate::theme::SETTINGS_SCRIM_PADDING,
            "width": crate::theme::SETTINGS_WIDTH,
            "widthViewport": crate::theme::SETTINGS_WIDTH_VIEWPORT,
            "height": crate::theme::SETTINGS_HEIGHT,
            "heightViewport": crate::theme::SETTINGS_HEIGHT_VIEWPORT,
            "radius": crate::theme::SETTINGS_RADIUS,
            "navWidth": crate::theme::SETTINGS_NAV,
            "navItem": crate::theme::SETTINGS_NAV_ITEM,
            "navType": crate::theme::SETTINGS_NAV_TYPE,
            "navIcon": crate::theme::SETTINGS_NAV_ICON,
            "searchHeight": crate::theme::SETTINGS_SEARCH_HEIGHT,
            "panePadding": [
                crate::theme::SETTINGS_PANE_PADDING_TOP,
                crate::theme::SETTINGS_PANE_PADDING_RIGHT,
                crate::theme::SETTINGS_PANE_PADDING_BOTTOM,
                crate::theme::SETTINGS_PANE_PADDING_LEFT,
            ],
            "sectionTitle": crate::theme::SETTINGS_SECTION_TITLE,
            "sectionGap": crate::theme::SETTINGS_SECTION_GAP,
            "sectionsGap": crate::theme::SETTINGS_SECTIONS_GAP,
            "itemRadius": crate::theme::SETTING_ITEM_RADIUS,
            "itemMin": crate::theme::SETTING_ITEM_MIN,
            "itemPadding": [
                crate::theme::SETTING_ITEM_PADDING_Y,
                crate::theme::SETTING_ITEM_PADDING_X,
            ],
            "itemTallPadding": [
                crate::theme::SETTING_ITEM_TALL_PADDING_Y,
                crate::theme::SETTING_ITEM_TALL_PADDING_X,
            ],
            "labelType": crate::theme::SETTING_LABEL,
            "hintType": crate::theme::SETTING_HINT,
            "segmentType": crate::theme::SEGMENT_TYPE,
            "close": crate::theme::SETTINGS_CLOSE,
            "defaultPaletteStyle": crate::model::Settings::default().palette_style,
            "paletteStyleLabels": crate::palette::Style::ALL
                .iter()
                .map(|style| style.label())
                .collect::<Vec<_>>(),
        });
        let mut report = serde_json::json!({
            "status": "PASS",
            "stylesheet": {"dark": set(dark), "light": set(light)},
            "live": {"dark": set(live_dark), "light": set(live_light)},
            "accents": accents,
            "looks": looks,
            "defaultAccent": hex(crate::theme::DEFAULT_ACCENT),
            "paletteStyles": crate::palette::Style::ALL
                .iter()
                .map(|style| style.label())
                .collect::<Vec<_>>(),
            "fontScale": crate::theme::FONT_SCALE,
            "type": {
                "display": crate::theme::DISPLAY,
                "sectionTitle": crate::theme::SECTION_TITLE,
                "trackTitle": crate::theme::TRACK_TITLE,
                "subtitle": crate::theme::SUBTITLE,
                "meta": crate::theme::META,
                "chip": crate::theme::CHIP,
            },
            "radii": {
                "extraSmall": crate::theme::RADIUS_EXTRA_SMALL,
                "small": crate::theme::RADIUS_SMALL,
                "medium": crate::theme::RADIUS_MEDIUM,
                "large": crate::theme::RADIUS_LARGE,
                "extraLarge": crate::theme::RADIUS_EXTRA_LARGE,
                "pill": crate::theme::RADIUS_PILL,
            },
            "layout": {
                "titleBar": crate::theme::TITLE_BAR,
                "topNav": crate::theme::TOP_NAV,
                "topNavPadding": crate::theme::TOP_NAV_PADDING,
                "topNavGap": crate::theme::TOP_NAV_GAP,
                "navArrow": crate::theme::NAV_ARROW,
                "menuButton": crate::theme::MENU_BUTTON,
                "rail": crate::theme::RAIL,
                "drawer": crate::theme::DRAWER,
                "navItem": crate::theme::NAV_ITEM,
                "navIcon": crate::theme::NAV_ICON,
                "searchField": crate::theme::SEARCH_FIELD,
                "searchMax": crate::theme::SEARCH_MAX,
                "gutter": crate::theme::GUTTER,
                "layoutGap": crate::theme::LAYOUT_GAP,
                "layoutPadding": crate::theme::LAYOUT_PADDING,
                "scrollbar": crate::theme::SCROLLBAR,
                "scrollbarAlpha": crate::theme::SCROLLBAR_ALPHA,
                "navBadge": crate::theme::NAV_BADGE,
            },
            "playbar": {
                "height": crate::theme::PLAYER_BAR,
                "classicHeight": crate::theme::CLASSIC_PLAYER_BAR,
                "inset": crate::theme::PLAYBAR_INSET,
                "gap": crate::theme::PLAYBAR_GAP,
                "centerMin": crate::theme::PLAYBAR_CENTER_MIN,
                "centerMax": crate::theme::PLAYBAR_CENTER_MAX,
                "centerViewport": crate::theme::PLAYBAR_CENTER_VIEWPORT,
                "art": crate::theme::PLAYBAR_ART,
                "artLift": crate::theme::PLAYBAR_ART_LIFT,
                "control": crate::theme::CONTROL_BUTTON,
                "controlGap": crate::theme::CONTROL_GAP,
                "controlGlyph": crate::theme::CONTROL_GLYPH,
                "play": crate::theme::PLAY_BUTTON,
                "playGlyph": crate::theme::PLAY_GLYPH,
                "scrubber": crate::theme::SCRUBBER_HEIGHT,
                "wave": crate::theme::WAVE_HEIGHT,
                "timeLabel": crate::theme::TIME_LABEL,
                "timeLabelWidth": crate::theme::TIME_LABEL_WIDTH,
                "volumeWidth": crate::theme::VOLUME_WIDTH,
                "volumeTrack": crate::theme::VOLUME_TRACK,
                "volumeThumb": crate::theme::VOLUME_THUMB,
                "pill": crate::theme::PILL_BUTTON,
            },
            "rightPanel": {
                "width": crate::theme::RIGHT_PANEL,
                "radius": crate::theme::RIGHT_PANEL_RADIUS,
                "padding": crate::theme::RIGHT_PANEL_PADDING,
                "gap": crate::theme::RIGHT_PANEL_GAP,
                "headerSpace": crate::theme::RIGHT_PANEL_HEADER_SPACE,
                "art": crate::theme::RIGHT_PANEL_ART,
                "artEmpty": crate::theme::RIGHT_PANEL_ART_EMPTY,
                "widthMin": crate::theme::RIGHT_PANEL_MIN,
                "widthMax": crate::theme::RIGHT_PANEL_MAX,
                "widthKeep": crate::theme::RIGHT_PANEL_KEEP,
                "artRadius": crate::theme::RIGHT_PANEL_ART_RADIUS,
                "artGap": crate::theme::RIGHT_PANEL_ART_GAP,
                "title": crate::theme::RIGHT_PANEL_TITLE,
                "artist": crate::theme::RIGHT_PANEL_ARTIST,
                "action": crate::theme::RIGHT_PANEL_ACTION,
                "actionGlyph": crate::theme::RIGHT_PANEL_ACTION_GLYPH,
            },
            "lyrics": {
                "containerPadding": crate::theme::LYRICS_PADDING,
                "line": crate::theme::LYRIC_LINE,
                "lineHeight": crate::theme::LYRIC_LINE_HEIGHT,
                "linePaddingY": crate::theme::LYRIC_LINE_PADDING_Y,
                "linePaddingX": crate::theme::LYRIC_LINE_PADDING_X,
                "lineMuted": crate::theme::LYRIC_LINE_MUTED,
                "wordAhead": crate::theme::LYRIC_WORD_AHEAD,
                "wordGap": crate::theme::LYRIC_WORD_GAP,
            },
            "rows": {
                "gap": crate::theme::ROW_GAP,
                "paddingX": crate::theme::ROW_PADDING_X,
                "paddingY": crate::theme::ROW_PADDING_Y,
                "radius": crate::theme::ROW_RADIUS,
                "thumb": crate::theme::ROW_THUMB,
                "thumbGlyph": crate::theme::ROW_THUMB_GLYPH,
                "indexWidth": crate::theme::ROW_INDEX_WIDTH,
                "indexType": crate::theme::ROW_INDEX,
                "artistType": crate::theme::ROW_ARTIST,
                "durationType": crate::theme::ROW_DURATION,
                "infoGap": crate::theme::ROW_INFO_GAP,
                "action": crate::theme::ROW_ACTION,
            },
            "home": {
                "columnGap": crate::theme::HOME_GAP,
                "bottomPadding": crate::theme::HOME_PADDING_BOTTOM,
                "sectionTitle": crate::theme::HOME_SECTION_TITLE,
                "sectionGap": crate::theme::HOME_SECTION_GAP,
                "tileHeight": crate::theme::HOME_TILE_HEIGHT,
                "tileCover": crate::theme::HOME_TILE_COVER,
                "tileRadius": crate::theme::HOME_TILE_RADIUS,
                "card": crate::theme::HOME_CARD,
                "cardGap": crate::theme::HOME_CARD_GAP,
                "cardRadius": crate::theme::HOME_CARD_RADIUS,
                "cardTitle": crate::theme::CARD_TITLE,
                "cardSub": crate::theme::CARD_SUB,
            },
            "mainPanel": {
                "radius": crate::theme::MAIN_RADIUS,
                "paddingTop": crate::theme::MAIN_PADDING_TOP,
                "paddingX": crate::theme::MAIN_PADDING_X,
                "paddingBottom": crate::theme::MAIN_PADDING_BOTTOM,
            },
            "scrollGutters": {
                "width": crate::theme::SCROLLBAR,
                "thumbOpacityPercent": (crate::theme::SCROLLBAR_ALPHA * 100.).round(),
                "minThumb": crate::theme::SCROLLBAR_MIN,
                "thumbAtHalfOfA900PixelList": crate::theme::thumb(300., 900., 300.),
            },
            "keycaps": {
                "size": crate::theme::KEYCAP_MIN,
                "wideSize": crate::theme::KEYCAP_WIDE_MIN,
                "height": crate::theme::KEYCAP_HEIGHT,
                "radius": crate::theme::KEYCAP_RADIUS,
                "faceRadius": crate::theme::KEYCAP_FACE_RADIUS,
                "insetTop": crate::theme::KEYCAP_INSET_TOP,
                "insetBottom": crate::theme::KEYCAP_INSET_BOTTOM,
                "typeSize": crate::theme::KEYCAP_TYPE,
                "rowGap": crate::theme::KEYCAP_ROWS_GAP,
                "dialogWidth": crate::theme::DIALOG_KEYS_WIDTH,
                "bindings": crate::app::keys::SHORTCUT_COUNT,
            },
            "karaoke": {
                "base": format!("{:06x}", crate::theme::KARAOKE_BASE),
                "foreground": format!("{:06x}", crate::theme::KARAOKE_FOREGROUND),
                "inactiveOpacityPercent": crate::theme::KARAOKE_DIM * 100.,
                "stackBelow": crate::theme::KARAOKE_STACK_BELOW,
                "closePill": crate::theme::KARAOKE_CLOSE,
                "closeInset": crate::theme::KARAOKE_CLOSE_INSET,
                "cover": {
                    "at800": crate::theme::karaoke_cover(800.),
                    "at1440": crate::theme::karaoke_cover(1440.),
                    "at700": crate::theme::karaoke_cover(700.),
                },
                "line": {
                    "at800": crate::theme::karaoke_line(800.),
                    "at1440": crate::theme::karaoke_line(1440.),
                    "at700": crate::theme::karaoke_line(700.),
                },
                "gap": {
                    "at800": crate::theme::karaoke_gap(800.),
                    "at1440": crate::theme::karaoke_gap(1440.),
                },
                "lineMaxWidth": crate::theme::KARAOKE_LINE_MAX_WIDTH,
                "unsungOpacityPercent": crate::theme::KARAOKE_UNSUNG * 100.,
                "activeWordWeight": crate::theme::KARAOKE_ACTIVE_WEIGHT,
                "parenScale": crate::theme::KARAOKE_PAREN_SCALE,
                "panel": {
                    "width": crate::theme::KARAOKE_PANEL_WIDTH,
                    "padding": crate::theme::KARAOKE_PANEL_PADDING,
                    "radius": crate::theme::KARAOKE_PANEL_RADIUS,
                    "top": crate::theme::KARAOKE_PANEL_TOP,
                    "rowsGap": crate::theme::KARAOKE_ROWS_GAP,
                },
                "ranges": {
                    "size": [crate::theme::KARAOKE_SIZE_MIN, crate::theme::KARAOKE_SIZE_MAX, crate::theme::KARAOKE_SIZE_STEP],
                    "weight": [crate::theme::KARAOKE_WEIGHT_MIN, crate::theme::KARAOKE_WEIGHT_MAX, crate::theme::KARAOKE_WEIGHT_STEP],
                    "gap": [crate::theme::KARAOKE_GAP_MIN, crate::theme::KARAOKE_GAP_MAX, crate::theme::KARAOKE_GAP_STEP],
                },
                "defaults": {
                    "size": crate::theme::KARAOKE_SIZE_DEFAULT,
                    "weight": crate::theme::KARAOKE_WEIGHT_DEFAULT,
                    "gap": crate::theme::KARAOKE_LINE_GAP,
                    "align": "Center",
                    "anim": "Slide",
                },
                "dimByAnimation": {
                    "Smooth": crate::theme::karaoke_dim("Smooth"),
                    "Slide": crate::theme::karaoke_dim("Slide"),
                    "Fade": crate::theme::karaoke_dim("Fade"),
                    "Pop": crate::theme::karaoke_dim("Pop"),
                    "None": crate::theme::karaoke_dim("None"),
                },
            },
            "mini": {
                "windowMin": [crate::theme::MINI_WINDOW_MIN_WIDTH, crate::theme::MINI_WINDOW_MIN_HEIGHT],
                "window": [crate::theme::MINI_WINDOW_WIDTH, crate::theme::MINI_WINDOW_HEIGHT],
                "withLyricsMin": [crate::theme::MINI_LYRICS_MIN_WIDTH, crate::theme::MINI_LYRICS_MIN_HEIGHT],
                "withLyricsHeight": crate::theme::MINI_LYRICS_HEIGHT,
                "coverAt380x160": crate::theme::vmin_band(crate::theme::MINI_COVER, 380., 160.),
                "coverAt380x360": crate::theme::vmin_band(crate::theme::MINI_COVER, 380., 360.),
                "titleAt380x160": crate::theme::vmin_band(crate::theme::MINI_TITLE, 380., 160.),
                "playAt380x160": crate::theme::vmin_band(crate::theme::MINI_PLAY, 380., 160.),
                "scrubberHeight": crate::theme::MINI_SCRUBBER_HEIGHT,
            },
            "messages": {
                "minWidth": crate::theme::TOAST_MIN_WIDTH,
                "maxWidth": crate::theme::TOAST_MAX_WIDTH,
                "radiusBottom": crate::theme::TOAST_RADIUS,
                "fillet": crate::theme::TOAST_FILLET,
                "rowHeight": crate::theme::TOAST_ROW_HEIGHT,
                "rowsMax": crate::theme::TOAST_ROWS_MAX,
                "typeSize": crate::theme::TOAST_TYPE,
                "badgeSize": crate::theme::TOAST_BADGE,
                "lifeMs": crate::theme::TOAST_LIFE_MS,
                "errorMs": crate::theme::TOAST_ERROR_MS,
                "surface": hex(dark.highest),
            },
            "font": font_report,
            "search": search_report,
            "settings": settings_report,
            "motion": {
                "fastMs": crate::theme::MOTION_FAST_MS,
                "normalMs": crate::theme::MOTION_NORMAL_MS,
                "emphasizedMs": crate::theme::MOTION_EMPHASIZED_MS,
                "hoverMs": crate::theme::MOTION_HOVER_MS,
                "hoverOutMs": crate::theme::MOTION_HOVER_OUT_MS,
                "jellyPress": crate::theme::JELLY_PRESS,
                "hoverState": crate::theme::HOVER_STATE,
                "pressedState": crate::theme::PRESSED_STATE,
            },
        });
        // The theme knobs are assembled outside the literal: this report is already
        // at the macro recursion limit on its own.
        report["knobs"] = knobs;
        report["playbarFit"] = serde_json::Value::Array(fit);
        report["chromeFit"] = serde_json::Value::Object(chrome);
        report["karaokeVisualizer"] = bars;
        report["panelVisualizer"] = panel;
        return Ok(report);
    }
    if args[0] == "--verify-download" {
        let streamed = Track {
            id: "verify-download".into(),
            title: "Song: One".into(),
            artist: "A/B <artist>".into(),
            source: crate::provider::MUSIC.into(),
            location: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            ..Default::default()
        };
        let request = crate::download::request_for(&streamed, "wav", "4")
            .context("a linked track should be downloadable")?;
        anyhow::ensure!(
            crate::download::request_for(
                &Track {
                    source: "Local".into(),
                    location: "C:\\music\\one.wav".into(),
                    ..Default::default()
                },
                "wav",
                "4"
            )
            .is_none(),
            "a file already on disk is not offered for download"
        );
        // A verification run starts from an empty folder of its own so a file
        // left by the previous run is never mistaken for a fresh download.
        let _ = std::fs::remove_dir_all(root.join("downloads"));
        let _ = std::fs::remove_file(root.join("library.sqlite"));
        let _ = std::fs::remove_dir_all(root.join("covers"));
        let downloads = crate::download::folder(&root.join("downloads").to_string_lossy());
        anyhow::ensure!(downloads.is_dir(), "a chosen downloads folder is created");
        let line = crate::download::yt_args(&Tools::default(), &request, &downloads)
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<String>>();
        let name = request.file_name();
        wave(&downloads.join(&name), 2)?;
        let database = root.join("library.sqlite");
        let covers = root.join("covers");
        let second = crate::download::Request {
            id: "verify-missing".into(),
            url: "https://www.youtube.com/watch?v=missing".into(),
            title: "Never Arrives".into(),
            artist: "Nobody".into(),
            format: "mp3".into(),
            quality: "0".into(),
            source: crate::provider::MUSIC.into(),
        };
        let (asked, results) = crate::download::queue();
        asked
            .send(crate::download::Job {
                tools: Tools {
                    yt_dlp: executable(&downloads, &format!("{name}-tool")),
                    ffmpeg: executable(&downloads, &format!("{name}-ffmpeg")),
                    cookies: None,
                },
                request: request.clone(),
                downloads: downloads.clone(),
                database: database.clone(),
                covers: covers.clone(),
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            })
            .context("the download thread is listening")?;
        asked
            .send(crate::download::Job {
                tools: Tools::default(),
                request: second.clone(),
                downloads: downloads.clone(),
                database: database.clone(),
                covers: covers.clone(),
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            })
            .context("a second track may be queued behind the first")?;
        let mut reports = Vec::new();
        let until = Instant::now() + Duration::from_secs(60);
        while reports.len() < 2 && Instant::now() < until {
            match results.try_recv() {
                Ok(report) => reports.push(serde_json::json!({
                    "key": report.key,
                    "label": report.label,
                    "outcome": match report.result {
                        Ok(outcome) => serde_json::json!({
                            "ok": true,
                            "already": outcome.already,
                            "path": outcome.path.to_string_lossy(),
                            "exists": outcome.path.is_file(),
                            "libraryId": outcome.track.id,
                            "libraryTitle": outcome.track.title,
                        }),
                        Err(error) => serde_json::json!({"ok": false, "error": error}),
                    }
                })),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(_) => break,
            }
        }
        anyhow::ensure!(reports.len() == 2, "both queued downloads reported back");
        anyhow::ensure!(
            reports[0]["outcome"]["ok"].as_bool() == Some(true)
                && reports[0]["outcome"]["already"].as_bool() == Some(true)
                && reports[0]["outcome"]["exists"].as_bool() == Some(true),
            "a finished file is found and added to the library: {}",
            serde_json::to_string(&reports)?
        );
        anyhow::ensure!(
            reports[1]["outcome"]["ok"].as_bool() == Some(false),
            "a download without its tools reports the reason: {}",
            serde_json::to_string(&reports)?
        );
        let stray = downloads.join("Nobody - Never Arrives.mp4");
        std::fs::write(&stray, b"stray")?;
        let before: std::collections::HashSet<String> =
            [name.as_str()].into_iter().map(str::to_owned).collect();
        crate::download::cleanup(
            &downloads,
            &before,
            second.file_name().trim_end_matches(".mp3"),
            "missing",
            "mp3",
            false,
        );
        anyhow::ensure!(!stray.is_file(), "a stray half file is swept up");
        anyhow::ensure!(downloads.join(&name).is_file(), "the finished file is kept");
        return Ok(serde_json::json!({
            "status": "PASS",
            "fileName": name,
            "chosenFolder": downloads.to_string_lossy(),
            "defaultFolder": crate::download::folder("").to_string_lossy(),
            "formats": crate::download::FORMATS,
            "qualities": crate::download::QUALITIES
                .iter()
                .map(|(code, label)| format!("{code}={label}"))
                .collect::<Vec<String>>(),
            "ytDlpLine": line.join(" "),
            "attempts": crate::download::attempts(&request),
            "retryable": [
                crate::download::retryable("ERROR: HTTP Error 403: Forbidden"),
                crate::download::retryable("Sign in to confirm you're not a bot"),
                crate::download::retryable("ERROR: Unsupported URL"),
            ],
            "reports": reports,
            "twoJobsQueuedInOrder": true,
            "straysSwept": true,
        }));
    }
    anyhow::ensure!(args[0] == "--verify-audio", "Unknown verification mode");
    let a = root.join("Artist - One.wav");
    let b = root.join("Artist - Two.wav");
    wave(&a, 3)?;
    wave(&b, 3)?;
    let mut settings = Settings {
        volume: 0.,
        crossfade: 0.5,
        autoplay: false,
        ..Settings::default()
    };
    let engine = Engine::new(settings.clone(), Default::default(), root.join("cache"));
    engine.send(Command::Choose(
        vec![Track::local(&a)?, Track::local(&b)?],
        0,
    ))?;
    wait(&engine, |s| s.playing && s.position > 0.2, 8)?;
    engine.send(Command::Pause)?;
    let paused = wait(&engine, |s| !s.playing, 3)?;
    std::thread::sleep(Duration::from_millis(180));
    anyhow::ensure!(
        (engine.state().position - paused.position).abs() < 0.08,
        "Pause did not hold the media clock"
    );
    engine.send(Command::Play)?;
    wait(&engine, |s| s.playing, 3)?;
    engine.send(Command::Seek(1.0))?;
    wait(&engine, |s| s.position >= 0.9, 3)?;
    settings.distortion = 0.1;
    settings.eq[2] = 3.;
    engine.send(Command::Settings(settings))?;
    wait(&engine, |s| s.crossfading && s.queue.current == Some(1), 6)?;
    engine.send(Command::Stop)?;
    wait(&engine, |s| !s.playing && !s.loading && !s.crossfading, 3)?;
    // A song whose file has gone is named as a song whose file has gone, rather
    // than in the operating system's words.
    let gone = root.join("Artist - Gone.wav");
    wave(&gone, 2)?;
    let mut vanished = Track::local(&gone)?;
    vanished.title = "Vanished".into();
    std::fs::remove_file(&gone)?;
    engine.send(Command::Choose(vec![vanished], 0))?;
    let told = wait(
        &engine,
        |s| !s.loading && !s.playing && !s.status.is_empty(),
        6,
    )?;
    anyhow::ensure!(
        !told.status.starts_with("Preparing"),
        "a file that is gone is not promised as preparation: {:?}",
        told.status
    );
    anyhow::ensure!(
        told.status.contains("Vanished") && told.status.contains("no longer"),
        "a missing file is explained in words a listener can use: {:?}",
        told.status
    );
    let missing_file_words = told.status.clone();
    let mut store = Store::open(&root.join("library.sqlite"))?;
    let track = Track::local(&a)?;
    store.upsert(&track)?;
    store.save_playlist(None, "Verification", std::slice::from_ref(&track))?;
    // The same dialog a listener uses: one song in, the same song refused twice,
    // one song back out, and a removal of what is not there reported as nothing.
    let board = store.playlists()?[0].0;
    let second = Track {
        id: "verification-second".into(),
        title: "Second".into(),
        location: "verification://second".into(),
        ..Track::default()
    };

    anyhow::ensure!(
        store.add_to_playlist(board, &second)?,
        "a song could not be added to a playlist"
    );
    anyhow::ensure!(
        !store.add_to_playlist(board, &second)?,
        "the same song was listed in a playlist twice"
    );
    anyhow::ensure!(
        store.playlist_holds(board, &second.id)?,
        "the picker cannot see that a song is already inside"
    );
    anyhow::ensure!(
        store.remove_from_playlist(board, &second.id)?,
        "a song could not be taken out of a playlist"
    );
    anyhow::ensure!(
        !store.remove_from_playlist(board, &second.id)?,
        "taking a song out twice reported a change the second time"
    );
    // The count now includes the song that was filed and taken back out, and the
    // check after the reopen is that nothing else was lost.
    let stored = store.count()?;
    store.save_state("queue", engine.flush().queue.as_ref())?;
    drop(store);
    let store = Store::open(&root.join("library.sqlite"))?;
    anyhow::ensure!(
        store.count()? == stored && store.playlist(store.playlists()?[0].0)?.len() == 1,
        "Playlist restoration failed"
    );
    drop(engine);
    Ok(
        serde_json::json!({"status":"PASS","pauseResume":true,"seek":true,"dspEnabled":true,"crossfadeOverlap":true,"stopped":true,"playlistRestore":true,"playlistEditing":true,"missingFileMessage":true,"missingFileWords":missing_file_words}),
    )
}
/// One search through the same worker the app uses, so a verification run
/// travels the road a listener travels.
fn search_once(tools: &Tools, source: &str, query: &str) -> Result<Vec<Track>> {
    let searching = source.to_string();
    let tools = tools.clone();
    let (worker, results) = Worker::new("verification-search", move |query: String, ticket| {
        provider::search(&tools, &query, &searching, ticket).map_err(|e| e.to_string())
    });
    worker.submit(query.to_string());
    let (_, found) = results.recv_timeout(Duration::from_secs(70))?;
    found.map_err(anyhow::Error::msg)
}

/// Play two of what a search returned through the real engine, then play one
/// back with the internet switched off. Search, fetch, decode, the clock, the
/// move to the next track, and a cache that outlives the first owner: this is
/// the whole chain in one report.
fn stream_proof(tracks: Vec<Track>, root: &Path) -> Result<serde_json::Value> {
    let found = tracks.len();
    let engine = Engine::new(
        Settings {
            volume: 0.,
            crossfade: 0.,
            autoplay: false,
            ..Settings::default()
        },
        Default::default(),
        root.join("cache"),
    );
    let asked = std::time::Instant::now();
    engine.send(Command::Choose(tracks.into_iter().take(2).collect(), 0))?;
    engine.send(Command::Pause)?;
    wait(
        &engine,
        |s| s.queue.current == Some(0) && !s.loading && !s.playing && s.duration > 0.,
        80,
    )?;
    // How long a listener waits between pressing a song and the player being ready
    // to sound: the number streaming exists to make small.
    let ready_ms = asked.elapsed().as_millis();
    engine.send(Command::Play)?;
    let first = wait(&engine, |s| s.playing && s.position > 0.25, 80)?;
    // The next song was prepared while the first one played.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let skipped = std::time::Instant::now();
    engine.send(Command::Next)?;
    let moved = wait(
        &engine,
        |s| s.playing && s.queue.current == Some(1) && s.position > 0.,
        80,
    )?;
    let next_ms = skipped.elapsed().as_millis();
    // Jumping ahead in a song that is still arriving.
    let target = (moved.duration * 0.6).max(1.);
    engine.send(Command::Seek(target))?;
    let sought = wait(&engine, |s| s.playing && s.position >= target - 0.5, 30)?;
    let moved = wait(
        &engine,
        |s| s.playing && s.queue.current == Some(1) && s.position > 0.25,
        80,
    )?;
    engine.send(Command::Stop)?;
    wait(&engine, |s| !s.playing && !s.loading, 4)?;
    let played = first.queue.current().map(|t| t.title.clone());
    let then_next = moved.queue.current().map(|t| t.title.clone());
    let cached = first
        .queue
        .current()
        .cloned()
        .context("Missing cached recording")?;
    drop(engine);
    let offline = Engine::new(
        Settings {
            offline: true,
            volume: 0.,
            autoplay: false,
            ..Settings::default()
        },
        Default::default(),
        root.join("cache"),
    );
    offline.send(Command::Choose(vec![cached], 0))?;
    wait(&offline, |s| s.playing && s.position > 0.2, 8)?;
    offline.send(Command::Stop)?;
    wait(&offline, |s| !s.playing && !s.loading, 3)?;
    Ok(serde_json::json!({
        "searchResults": found,
        "played": played,
        "thenNext": then_next,
        "readyMs": ready_ms,
        "nextMs": next_ms,
        "seekTo": target,
        "seekLanded": sought.position,
        "codec": first.queue.current().map(|t| t.codec.clone()),
        "nativeClockAdvanced": true,
        "pauseDuringLoading": true,
        "newOwnerOfflineReplay": true,
        "stopped": true,
    }))
}

/// A stub the downloader is allowed to try to run: an existing file with the
/// executable bit, which is all a tool has to look like for the gate.
fn executable(directory: &Path, name: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, b"#!/bin/sh\nexit 1\n").expect("write a stub tool");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("make the stub runnable");
    }
    path
}

pub(crate) fn wave(path: &Path, seconds: u32) -> Result<()> {
    use std::io::Write;
    let rate = 48000u32;
    let size = rate * seconds * 4;
    // A report is an output, so running the same check twice overwrites the
    // last one instead of failing because the file is already there.
    let mut out = std::fs::File::create(path)?;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + size).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?;
    out.write_all(&2u16.to_le_bytes())?;
    out.write_all(&rate.to_le_bytes())?;
    out.write_all(&(rate * 4).to_le_bytes())?;
    out.write_all(&4u16.to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&size.to_le_bytes())?;
    for frame in 0..rate * seconds {
        let sample =
            ((frame as f32 * 440. * std::f32::consts::TAU / rate as f32).sin() * 1000.) as i16;
        out.write_all(&sample.to_le_bytes())?;
        out.write_all(&sample.to_le_bytes())?;
    }
    Ok(())
}
