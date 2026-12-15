//! Brings the app window to the front where a plain focus request is not enough.
//!
//! Only KDE Wayland needs this. iced's focus request is a no-op there (winit has
//! no Wayland implementation for it), so we ask KWin to raise the window instead.
//! Everything here is Linux only, other platforms get nothing to call.

/// Asks the desktop to raise DePlace's main window. Does nothing where the
/// focus request alone already works, and only logs when raising fails.
#[cfg(target_os = "linux")]
pub async fn focus_window() {
    if !needs_kwin_help() {
        tracing::trace!("The focus request is enough here, not asking KWin.");
        return;
    }

    if let Err(error) = linux::raise_through_kwin().await {
        tracing::warn!("Could not raise the window through KWin: {error:#}");
    }
}

/// Same as [`focus_window`], but for a window that is still being created, so
/// it waits for the window to be mapped before looking for it.
#[cfg(target_os = "linux")]
pub async fn focus_window_after_open() {
    tokio::time::sleep(core::time::Duration::from_millis(500)).await;
    focus_window().await;
}

/// Wayland ignores focus requests from non-privileged clients.
#[cfg(target_os = "linux")]
fn needs_kwin_help() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|session| session == "wayland")
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU32, Ordering},
    };

    use anyhow::Context;
    use futures_util::StreamExt;
    use zbus::{Connection, MatchRule, MessageStream, Proxy};

    const KWIN_DESTINATION: &str = "org.kde.KWin";
    const SCRIPTING_PATH: &str = "/Scripting";
    const SCRIPTING_INTERFACE: &str = "org.kde.kwin.Scripting";
    const SCRIPT_INTERFACE: &str = "org.kde.kwin.Script";

    /// Counts loads so that every attempt gets a plugin name KWin has not seen yet.
    static ATTEMPT: AtomicU32 = AtomicU32::new(0);

    /// Loads a throwaway KWin script that activates our window, runs it, and
    /// unloads it again so that nothing is left behind in KWin's config.
    pub(super) async fn raise_through_kwin() -> anyhow::Result<()> {
        let connection = Connection::session()
            .await
            .context("There is no session bus to reach KWin on")?;

        let scripting = Proxy::new(
            &connection,
            KWIN_DESTINATION,
            SCRIPTING_PATH,
            SCRIPTING_INTERFACE,
        )
        .await
        .context("KWin's scripting interface is not there")?;

        let path = script_path()?;
        fs::write(&path, script())
            .with_context(|| format!("Could not write the focus script to {}", path.display()))?;

        let plugin = format!(
            "deplace-focus-{}-{}",
            std::process::id(),
            ATTEMPT.fetch_add(1, Ordering::Relaxed)
        );

        let id: i32 = scripting
            .call(
                "loadScript",
                &(path.to_string_lossy().as_ref(), plugin.as_str()),
            )
            .await
            .context("KWin refused to load the focus script")?;

        let script = Proxy::new(
            &connection,
            KWIN_DESTINATION,
            format!("/Scripting/Script{id}"),
            SCRIPT_INTERFACE,
        )
        .await
        .context("KWin did not expose the loaded script")?;

        // Subscribed before running, so that nothing the script says is missed.
        let reports = listen_to_script_reports(&connection).await;

        // KWin 5 called the method `start`, KWin 6 calls it `run`.
        let outcome = match script.call_method("run", &()).await {
            Ok(_) => Ok(()),
            Err(error) => {
                tracing::trace!("`run` failed ({error}), trying the old name `start`.");
                script.call_method("start", &()).await.map(drop)
            }
        };

        if let Some(reports) = reports {
            log_script_reports(reports).await;
        }

        if let Err(error) = scripting
            .call_method("unloadScript", &(plugin.as_str()))
            .await
        {
            tracing::warn!("Could not unload the focus script from KWin: {error}");
        }

        if let Err(error) = fs::remove_file(&path) {
            tracing::trace!("Could not remove the focus script again: {error}");
        }

        outcome.context("Could not run the focus script")?;
        tracing::debug!("Asked KWin to raise the window with script {id}.");

        Ok(())
    }

    /// The script's own `print` calls, so that we can see what it found and did.
    async fn listen_to_script_reports(connection: &Connection) -> Option<MessageStream> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(SCRIPT_INTERFACE)
            .and_then(|rule| rule.member("print"))
            .map(|rule| rule.build());

        let rule = match rule {
            Ok(rule) => rule,
            Err(error) => {
                tracing::trace!("Could not build the focus script's match rule: {error}");
                return None;
            }
        };

        match MessageStream::for_match_rule(rule, connection, Some(16)).await {
            Ok(reports) => Some(reports),
            Err(error) => {
                tracing::trace!("Could not listen to the focus script: {error}");
                None
            }
        }
    }

    /// Drains what the script printed, waiting a moment for the last line.
    async fn log_script_reports(mut reports: MessageStream) {
        let mut lines = 0usize;

        while let Ok(Some(Ok(message))) =
            tokio::time::timeout(core::time::Duration::from_millis(300), reports.next()).await
        {
            match message.body().deserialize::<String>() {
                Ok(text) => {
                    lines += 1;
                    tracing::debug!("{text}");
                }
                Err(error) => tracing::trace!("Unreadable focus script report: {error}"),
            }
        }

        if lines == 0 {
            tracing::debug!("The focus script said nothing, look for `js:` in the KWin journal.");
        }
    }

    /// Where the throwaway script is put, next to the user's own runtime files.
    fn script_path() -> anyhow::Result<PathBuf> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);

        fs::create_dir_all(&dir).with_context(|| format!("Could not create {}", dir.display()))?;

        Ok(dir.join(format!("deplace-focus-{}.js", std::process::id())))
    }

    /// Matches our window by application id, and by title while a freshly
    /// created window has no application id yet.
    fn script() -> String {
        let app_name = crate::APP_NAME;
        let human_name = crate::APP_HUMAN_NAME.to_lowercase();

        format!(
            r#"
let wanted = ["{app_name}"];
let titlePart = "{human_name}";
function describe(window) {{
    return "[" + String(window.resourceClass) + "/" + String(window.desktopFileName)
        + "/" + String(window.caption) + "/normal=" + window.normalWindow + "]";
}}
let windows = (typeof workspace.windowList === "function")
    ? workspace.windowList()
    : workspace.clientList();
let byAppId = windows.filter(function (window) {{
    let ids = [String(window.resourceClass || ""), String(window.desktopFileName || "")];
    return ids.some(function (id) {{
        return wanted.indexOf(id.toLowerCase().replace(/\.desktop$/, "")) !== -1;
    }});
}});
// A window that was just created has no app id yet, so its title is the only
// thing to go by. Requiring the title to start with our name keeps a terminal
// whose title merely mentions the project out of the list.
let matches = byAppId.length > 0 ? byAppId : windows.filter(function (window) {{
    return window.normalWindow === true
        && String(window.caption || "").toLowerCase().indexOf(titlePart) === 0;
}});
print("deplace-focus: apis activeWindow=" + typeof workspace.activeWindow
    + " activateWindow=" + typeof workspace.activateWindow
    + " byAppId=" + byAppId.length
    + " matches=" + matches.length + "/" + windows.length);
if (matches.length === 0) {{
    print("deplace-focus: windows " + windows.map(describe).join(" "));
}} else {{
    let target = matches[0];
    print("deplace-focus: target " + describe(target) + " minimized=" + target.minimized
        + " window.activate=" + typeof target.activate);
    if (target.minimized) {{
        target.minimized = false;
    }}
    let done = false;
    try {{
        workspace.activeWindow = target;
        done = workspace.activeWindow === target;
        print("deplace-focus: activeWindow assignment took=" + done);
    }} catch (error) {{
        print("deplace-focus: activeWindow assignment threw " + error);
    }}
    if (!done && typeof workspace.activateWindow === "function") {{
        try {{
            workspace.activateWindow(target);
            done = workspace.activeWindow === target;
            print("deplace-focus: activateWindow took=" + done);
        }} catch (error) {{
            print("deplace-focus: activateWindow threw " + error);
        }}
    }}
    if (!done && typeof target.activate === "function") {{
        try {{
            target.activate();
            done = workspace.activeWindow === target;
            print("deplace-focus: window.activate took=" + done);
        }} catch (error) {{
            print("deplace-focus: window.activate threw " + error);
        }}
    }}
    print("deplace-focus: activeWindow is now "
        + (workspace.activeWindow ? String(workspace.activeWindow.caption) : "nothing"));
}}
"#
        )
    }
}
