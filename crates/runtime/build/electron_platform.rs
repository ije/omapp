use std::{collections::BTreeMap, fmt::Write};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Behavior {
  Native,
  Throw,
  Reject,
  FailedEvent,
  False,
  True,
  Absent,
  Ignore,
  MenuCheck,
  EmptyImage,
  EmptySession,
  NoEvent,
  HostLocale,
  Guarded,
  Animations,
  Empty,
  NotAtLogin,
  Keys,
  Drawn,
}
use Behavior::*;

struct Group {
  owner: &'static str,
  members: &'static str,
  wire: &'static str,
  mac: Behavior,
  windows: Behavior,
  linux: Behavior,
}

macro_rules! operations {
  ($($owner:literal { $($members:literal => $wire:literal, $mac:ident, $win:ident, $linux:ident;)* })*) => {
    &[$($(Group { owner: $owner, members: $members, wire: $wire, mac: $mac, windows: $win, linux: $linux },)*)*]
  };
}

const OPERATIONS: &[Group] = operations! {
  "BrowserWindow" {
    "center hide setMinimumSize setResizable unmaximize showInactive moveTop setMaximumSize setAlwaysOnTop" => "", Native, Native, Native;
    "blur" => "", Native, Native, Ignore;
    "setMovable setMinimizable setMaximizable setClosable" => "", Native, Native, Ignore;
    "setSkipTaskbar" => "", Ignore, Native, Ignore;
    "removeMenu" => "", Ignore, Ignore, Ignore;
    "setIcon" => "window.icon", Ignore, Native, Native;
    "setMenu" => "", MenuCheck, MenuCheck, MenuCheck;
    "setEnabled setFullScreenable" => "", Native, Native, Ignore;
    "setHiddenInMissionControl" => "", Native, Ignore, Ignore;
    "setBackgroundMaterial setShape setTouchBar previewFile closeFilePreview addTabbedWindow selectNextTab selectPreviousTab showAllTabs mergeAllWindows moveTabToNewWindow toggleTabBar blurWebView showDefinitionForSelection" => "", Ignore, Ignore, Ignore;
    "setThumbarButtons isTabletMode" => "", False, False, False;
    "setHasShadow" => "", Native, Native, Ignore;
    "setIgnoreMouseEvents setAspectRatio setFocusable" => "", Native, Native, Native;
    "flashFrame" => "", Native, Native, Ignore;
    "setProgressBar" => "app.progress", Native, Native, Native;
    "setVisibleOnAllWorkspaces" => "", Native, Ignore, Native;
    "isVisibleOnAllWorkspaces" => "", Native, False, Native;
    "setVibrancy" => "", Native, Ignore, Ignore;
    "setOpacity" => "", Native, Native, Native;
    "getOpacity" => "", Native, Native, Native;
    "setContentProtection" => "", Native, Native, Ignore;
    "isContentProtected" => "", Native, Native, False;
    "setBounds setContentBounds setPosition" => "", Native, Native, Native;
  }
  "app" {
    "requestSingleInstanceLock" => "app.singleInstance", Native, Native, Native;
    "releaseSingleInstanceLock" => "app.releaseInstance", Native, Native, Native;
    "hasSingleInstanceLock" => "", Native, Native, Native;
    "setAsDefaultProtocolClient isDefaultProtocolClient" => "app.protocolClient", Native, False, Native;
    "showAboutPanel setAboutPanelOptions" => "app.about", Native, Ignore, Ignore;
    "getLoginItemSettings" => "app.loginItem", Native, Native, NotAtLogin;
    "setLoginItemSettings" => "app.loginItem", Native, Native, Ignore;
    "dock" => "", Native, Absent, Absent;
    "getBadgeCount badgeCount" => "", Native, Absent, Native;
    "isEmojiPanelSupported" => "", Native, Native, False;
    "hide show" => "app.hidden", Native, Absent, Absent;
    "isHidden isActive" => "app.state", Native, Absent, Absent;
    "setActivationPolicy" => "app.activationPolicy", Native, Absent, Absent;
    "setBadgeCount" => "app.badge", Native, Absent, Native;
    "showEmojiPanel" => "app.emojiPanel", Native, Native, Absent;
    "addRecentDocument clearRecentDocuments" => "app.recentDocument", Native, Native, Absent;
    "getLocale getSystemLocale getPreferredSystemLanguages getLocaleCountryCode" => "app.locale", Native, Native, HostLocale;
    "removeAsDefaultProtocolClient" => "", False, Native, False;
    "getFileIcon" => "image.fileIcon", Native, EmptyImage, EmptyImage;
    "getGPUInfo" => "app.gpu", Native, Empty, Empty;
    "getApplicationNameForProtocol" => "app.protocolApp", Native, Empty, Empty;
    "getApplicationInfoForProtocol" => "app.protocolApp", Native, Reject, Reject;
    "isInApplicationsFolder setSecureKeyboardEntryEnabled isSecureKeyboardEntryEnabled getRecentDocuments" => "", Native, Absent, Absent;
    "setUserActivity getCurrentActivityType invalidateCurrentActivity resignCurrentActivity updateCurrentActivity" => "", Ignore, Absent, Absent;
    "moveToApplicationsFolder" => "", Throw, Absent, Absent;
    "setAccessibilitySupportEnabled setAccessibilitySupportFeatures" => "", Native, Native, Native;
    "accessibility-support-changed" => "", Native, Native, Native;
    "configureHostResolver disableDomainBlockingFor3DAPIs setClientCertRequestPasswordHandler configureWebAuthn startAppShimServer stopAppShimServer" => "", Ignore, Ignore, Ignore;
    "render-process-gone child-process-gone login certificate-error select-client-certificate gpu-info-update did-become-active did-resign-active continue-activity" => "", NoEvent, NoEvent, NoEvent;
    "activate open-url open-file" => "", Native, NoEvent, NoEvent;
    "second-instance" => "", Native, Native, Native;
  }
  "app.dock" {
    "bounce" => "app.attention", Native, Absent, Absent;
    "cancelBounce" => "app.cancelAttention", Native, Absent, Absent;
    "downloadFinished" => "app.downloadFinished", Native, Absent, Absent;
    "setIcon" => "app.icon", Native, Absent, Absent;
    "setMenu" => "app.dockMenu", Native, Absent, Absent;
  }
  "WebContentsView" {
    "cut copy paste pasteAndMatchStyle" => "", Native, Throw, Throw;
    "undo redo delete selectAll unselect replace replaceMisspelling insertText" => "", Native, Native, Native;
  }
  "View" {
    "setBackgroundColor setBorderRadius setBackgroundBlur setLayout" => "", Ignore, Ignore, Ignore;
  }
  "clipboard" {
    "readText" => "clipboard.readText", Native, Native, Native;
    "readHTML" => "clipboard.readHTML", Native, Native, Native;
    "readRTF readImage readBuffer" => "clipboard.read", Native, Native, Native;
    "write writeText writeHTML writeRTF writeImage writeBuffer" => "clipboard.write", Native, Native, Native;
    "availableFormats" => "clipboard.formats", Native, Native, Native;
    "has" => "clipboard.formats", Native, Native, Native;
    "clear" => "clipboard.clear", Native, Native, Native;
    "selection" => "clipboard.primary", Ignore, Ignore, Native;
  }
  "shell" {
    "openExternal" => "shell.openExternal", Native, Native, Native;
    "openPath" => "shell.openPath", Native, Native, Native;
    "showItemInFolder" => "shell.showItemInFolder", Native, Native, Native;
    "trashItem" => "shell.trash", Native, Native, Native;
    "beep" => "shell.beep", Native, Native, Ignore;
  }
  "dialog" {
    "showOpenDialog" => "dialog.open", Native, Native, Native;
    "showOpenDialogSync" => "dialog.open", Native, Native, Native;
    "showSaveDialog" => "dialog.save", Native, Native, Native;
    "showSaveDialogSync" => "dialog.save", Native, Native, Native;
    "showMessageBox showMessageBoxSync" => "dialog.message", Native, Native, Native;
    "showErrorBox" => "dialog.message", Native, Native, Native;
  }
  "Notification" {
    "isSupported" => "", Native, False, Native;
    "show" => "notification.show", Native, FailedEvent, Native;
    "close" => "notification.close", Native, Guarded, Native;
  }
  "nativeTheme" {
    "themeSource" => "theme.set", Native, Native, Native;
    "shouldUseDarkColors shouldUseHighContrastColors shouldUseDarkColorsForSystemIntegratedUI shouldUseInvertedColorScheme inForcedColorsMode prefersReducedTransparency shouldDifferentiateWithoutColor" => "theme.get", Native, Native, Native;
  }
  "Menu" {
    "setApplicationMenu" => "menu.set", Native, Keys, Keys;
    "popup" => "menu.popup", Native, Native, Drawn;
    "sendActionToFirstResponder" => "menu.action", Native, Ignore, Ignore;
  }
  "Tray" {
    "constructor" => "tray.create", Native, Native, Native;
    "destroy" => "tray.destroy", Native, Native, Native;
    "setImage" => "tray.image", Native, Native, Native;
    "setPressedImage" => "tray.pressedImage", Native, Native, Native;
    "setToolTip" => "tray.toolTip", Native, Native, Native;
    "setTitle" => "tray.title", Native, Native, Native;
    "getTitle" => "tray.getTitle", Native, Native, Native;
    "getGUID" => "tray.guid", Native, Native, Native;
    "getBounds" => "tray.bounds", Native, Native, Native;
    "setIgnoreDoubleClickEvents" => "tray.ignoreDoubleClick", Native, Native, Native;
    "getIgnoreDoubleClickEvents" => "tray.getIgnoreDoubleClick", Native, Native, Native;
    "setContextMenu" => "tray.menu", Native, Native, Native;
    "popUpContextMenu" => "tray.popup", Native, Native, Native;
    "closeContextMenu" => "tray.close", Native, Native, Native;
    "displayBalloon removeBalloon" => "tray.balloon", Ignore, Native, Ignore;
    "focus" => "tray.focus", Ignore, Native, Ignore;
  }
  "safeStorage" {
    "isEncryptionAvailable" => "safeStorage.available", Native, Native, Native;
    "encryptString" => "safeStorage.encrypt", Native, Native, Native;
    "decryptString" => "safeStorage.decrypt", Native, Native, Native;
    "isAsyncEncryptionAvailable encryptStringAsync decryptStringAsync" => "", Native, Native, Native;
  }
  "globalShortcut" {
    "register" => "shortcut.register", Native, Native, Native;
    "registerAll" => "shortcut.register", Native, Native, Native;
    "unregister unregisterAll" => "shortcut.unregister", Native, Native, Native;
  }
  "powerSaveBlocker" {
    "start" => "power.block", Native, Native, Native;
    "stop" => "power.unblock", Native, Native, Native;
  }
  "powerMonitor" {
    "on addListener prependListener" => "power.init", Native, Native, Native;
    "getSystemIdleTime getSystemIdleState" => "power.idle", Native, Native, Native;
    "getCurrentThermalState" => "power.thermal", Native, Native, Throw;
    "isOnBatteryPower onBatteryPower" => "power.battery", Native, Native, Native;
  }
  "systemPreferences" {
    "getAccentColor" => "prefs.color", Native, Native, Native;
    "getColor getSystemColor" => "prefs.color", Native, Throw, Throw;
    "getEffectiveAppearance effectiveAppearance" => "prefs.appearance", Native, Throw, Throw;
    "getMediaAccessStatus" => "prefs.media", Native, Throw, Throw;
    "askForMediaAccess" => "prefs.askMedia", Native, Reject, Reject;
    "promptTouchID" => "prefs.promptTouchID", Native, Reject, Reject;
    "canPromptTouchID" => "prefs.touchID", Native, Throw, Throw;
    "isTrustedAccessibilityClient" => "prefs.trusted", Native, Throw, Throw;
    "getUserDefault" => "prefs.getDefault", Native, Throw, Throw;
    "setUserDefault" => "prefs.setDefault", Native, Throw, Throw;
    "removeUserDefault" => "prefs.removeDefault", Native, Throw, Throw;
    "registerDefaults" => "prefs.registerDefaults", Native, Throw, Throw;
    "isSwipeTrackingFromScrollEventsEnabled" => "prefs.swipe", Native, Throw, Throw;
    "getAnimationSettings" => "prefs.animation", Native, Animations, Native;
    "subscribeNotification subscribeLocalNotification subscribeWorkspaceNotification" => "prefs.subscribe", Native, Throw, Throw;
    "postNotification postLocalNotification postWorkspaceNotification" => "prefs.post", Native, Throw, Throw;
  }
  "screen" {
    "getAllDisplays getPrimaryDisplay getDisplayNearestPoint getDisplayMatching" => "screen.displays", Native, Native, Native;
    "on addListener prependListener" => "screen.displays", Native, Native, Native;
    "getCursorScreenPoint" => "screen.cursor", Native, Native, Native;
  }
  "net" {
    "isOnline online" => "", Native, True, Native;
  }
  "session" {
    "clearStorageData clearCache cookies.get cookies.remove" => "", Native, EmptySession, EmptySession;
  }
  "utilityProcess" {
    "fork" => "", Native, Throw, Native;
  }
};

impl Group {
  fn behavior(&self, target: &str) -> Behavior {
    match target {
      "macos" => self.mac,
      "windows" => self.windows,
      "linux" => self.linux,
      _ => panic!("Unknown desktop target {target}"),
    }
  }
}

pub struct Platform {
  suffix: String,
  members: BTreeMap<String, (Behavior, String)>,
  unavailable: BTreeMap<String, (&'static str, String)>,
  window_overrides: String,
}

impl Platform {
  pub fn new(target: &str) -> Self {
    let os = match target {
      "macos" => "darwin",
      "windows" => "win32",
      "linux" => "linux",
      _ => panic!("Unknown desktop target {target}"),
    };
    let suffix = format!("() is not supported on {os}");
    let mut members = BTreeMap::new();
    let mut unavailable = BTreeMap::new();
    let mut stubs = Vec::new();
    let mut methods = Vec::new();
    for group in OPERATIONS {
      let behavior = group.behavior(target);
      for member in group.members.split_whitespace() {
        let public = format!("{}.{member}", group.owner);
        let mut wire = group.wire.to_owned();
        // WARNING: a wire that another member uses natively on this target can't stand for the unsupported ones.
        let shared = OPERATIONS
          .iter()
          .any(|other| other.wire == group.wire && other.behavior(target) == Native);
        if !wire.is_empty() && behavior != Native && shared {
          wire.clone_from(&public);
          unavailable.insert(wire.clone(), (group.wire, public.clone()));
        } else if !wire.is_empty() && behavior != Native {
          let (_, first) = unavailable
            .entry(wire.clone())
            .or_insert_with(|| (group.wire, public.clone()));
          if *first != public && matches!(behavior, Throw | Reject) {
            wire.clone_from(&public);
            assert!(
              unavailable
                .insert(wire.clone(), (group.wire, public.clone()))
                .is_none()
            );
          }
        }
        assert!(members.insert(public, (behavior, wire)).is_none());
        // bootstrap.js has the native form when a system has one, and the macOS form when none has.
        let written = if [group.mac, group.windows, group.linux].contains(&Native) {
          Native
        } else {
          group.mac
        };
        if group.owner == "BrowserWindow" && behavior != written {
          let body = match behavior {
            Throw => {
              stubs.push(format!("'{member}'"));
              continue;
            }
            Ignore => "() { state(this); }",
            False => "() { state(this); return false; }",
            _ => continue,
          };
          methods.push(format!("{member}{body}"));
        }
      }
    }
    let mut window_overrides = String::new();
    if !stubs.is_empty() {
      writeln!(window_overrides, "for (const method of [{}]) BaseWindow.prototype[method] = () => {{ throw Error('BrowserWindow.' + method + {suffix:?}); }};", stubs.join(",")).unwrap();
    }
    if !methods.is_empty() {
      writeln!(
        window_overrides,
        "Object.assign(BaseWindow.prototype, {{ {} }});",
        methods.join(",")
      )
      .unwrap();
    }
    Self {
      suffix,
      members,
      unavailable,
      window_overrides,
    }
  }

  pub fn javascript(&self, mut source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    while let Some((before, marker)) = source.split_once("__platform") {
      output.push_str(before);
      if let Some(rest) = marker.strip_prefix("WindowOverrides();") {
        output.push_str(&self.window_overrides);
        source = rest;
      } else if let Some(rest) = marker.strip_prefix("ErrorSuffix") {
        write!(output, "{:?}", self.suffix).unwrap();
        source = rest;
      } else if let Some(rest) = marker.strip_prefix("Name") {
        // `process.platform` of the target, for code that runs before `process` is there.
        write!(output, "'{}'", self.suffix.rsplit(' ').next().unwrap()).unwrap();
        source = rest;
      } else {
        let (kind, args) = marker
          .split_once("('")
          .expect("Invalid Electron platform expression");
        let (public, rest) = args
          .split_once("')")
          .expect("Expected an Electron member name");
        let (behavior, wire) = self
          .members
          .get(public)
          .unwrap_or_else(|| panic!("Unknown Electron member {public}"));
        match kind {
          "Available" => output.push_str(if *behavior == Native { "true" } else { "false" }),
          "Present" => output.push_str(if *behavior == Absent { "false" } else { "true" }),
          "Silent" => output.push_str(if *behavior == Ignore { "true" } else { "false" }),
          "Operation" if !wire.is_empty() => write!(output, "'{wire}'").unwrap(),
          _ => panic!("Invalid Electron platform expression {kind} for {public}"),
        }
        source = rest;
      }
    }
    output.push_str(source);
    output
  }

  pub fn native_dispatch(&self) -> String {
    let mut code = format!(
      "const UNSUPPORTED: &str = {:?};\nfn native_operation(op: &str) -> (&str, Option<&'static str>) {{\n",
      self.suffix
    );
    if self.unavailable.is_empty() {
      code.push_str("(op, None)\n");
    } else {
      code.push_str("match op {\n");
      for (key, (wire, public)) in &self.unavailable {
        writeln!(code, "{key:?} => ({wire:?}, Some({public:?})),").unwrap();
      }
      code.push_str("_ => (op, None),\n}\n");
    }
    code.push_str("}\n");
    code
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::{collections::BTreeSet, fs, path::Path};

  #[test]
  fn compatibility_matrix() {
    let mut sections = BTreeMap::<_, Vec<String>>::new();
    let mut names = BTreeSet::new();
    for group in OPERATIONS {
      let label = |behavior| match behavior {
        Native => "Supported",
        Throw => "Throws",
        Reject => "Rejects promise",
        FailedEvent => "Emits `failed`",
        False => "Returns false",
        True => "Returns true",
        Absent => "Absent",
        Ignore => "No effect",
        MenuCheck => "Validates menu only",
        EmptyImage => "Empty image",
        EmptySession => "Empty until first view¹",
        NoEvent => "Event does not fire",
        HostLocale => "Host locale",
        Guarded => "No active registration",
        Animations => "Animations on",
        Empty => "Returns empty",
        NotAtLogin => "Returns `openAtLogin: false`",
        Keys => "No menu bar, accelerators work",
        Drawn => "Draws a list in the window",
      };
      let common = (
        group.owner,
        label(group.mac),
        label(group.windows),
        label(group.linux),
      );
      for member in group.members.split_whitespace() {
        assert!(names.insert((group.owner, member)), "Duplicate {member}");
        sections
          .entry(common)
          .or_default()
          .push(format!("`{member}`"));
      }
    }
    let mut matrix =
      String::from("| API | Members | macOS | Windows | Linux |\n|---|---|---|---|---|\n");
    for ((owner, mac, windows, linux), members) in sections {
      writeln!(
        matrix,
        "| `{owner}` | {} | {mac} | {windows} | {linux} |",
        members.join(", ")
      )
      .unwrap();
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/COMPATIBILITY_ELECTRON.md");
    let doc = fs::read_to_string(&path).unwrap();
    let (before, rest) = doc.split_once("<!-- electron-platform -->\n").unwrap();
    let (old, after) = rest.split_once("<!-- /electron-platform -->").unwrap();
    if std::env::var_os("OMAPP_UPDATE_ELECTRON_DOCS").is_some() {
      fs::write(
        path,
        format!("{before}<!-- electron-platform -->\n{matrix}<!-- /electron-platform -->{after}"),
      )
      .unwrap();
    } else {
      assert_eq!(
        old, matrix,
        "Run OMAPP_UPDATE_ELECTRON_DOCS=1 cargo test -p omapp-runtime --test desktop compatibility_matrix"
      );
    }
  }
}
