// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The sidebar on its own: a small window that is always there, at the left or right edge of a
//! screen or floating, from which folders and workspaces open in Arke's window (this fork's own).
//!
//! It draws the same sidebar the windows have, which are without it meanwhile. The window's root is
//! [`SidePanel`] and not a `Workspace`, so everything that goes through Arke's windows (the
//! session, single window mode, folders from other programs) passes it by. The workspace inside
//! has a tab that is never shown; what opens something is handed to the window used last
//! ([`hand_on`]).
//!
//! The settings say where it is and how wide; what the user does to the window changes them.
//! Windows does the rest (`arke_platform::windows::side_panel`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gpui::{
    App, Context, Entity, Global, Subscription, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, div, prelude::*, px, size,
};

use crate::explorer::Services;
use crate::settings::{PanelAt, Settings, SettingsStore};
use crate::theme;
use crate::workspace::Workspace;

#[cfg(windows)]
use crate::platform::side_panel as native;

/// Ctrl+B in a window while the panel is out: the windows show their own sidebar too.
static OWN_TOO: AtomicBool = AtomicBool::new(false);

pub(crate) struct SidePanel {
    ws: Entity<Workspace>,
    _events: Subscription,
    /// The mean color of the desktop picture behind it.
    behind: Option<[f32; 3]>,
}

/// Whether `window` is the panel's.
pub(crate) fn is(window: &Window) -> bool {
    window.window_handle().downcast::<SidePanel>().is_some()
}
/// What Windows draws behind the panel: the desktop blurred.
pub(crate) fn background() -> gpui::WindowBackgroundAppearance {
    if theme::mica() {
        gpui::WindowBackgroundAppearance::Blurred
    } else {
        gpui::WindowBackgroundAppearance::Opaque
    }
}

/// The panel's glass.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glass {
    fill: gpui::Rgba,
    /// Its words are those of the dark theme: light.
    dark: bool,
}
/// The glass that lets `clear` percent of `behind` through, in the theme chosen (`dark`). Words
/// that would be hard to read over the two together are in the colors of the other theme.
fn glass(dark: bool, clear: u8, behind: Option<[f32; 3]>) -> Glass {
    let part = if dark { 0.125 } else { 0.965 };
    let a = 1. - f32::from(clear.min(100)) / 100.;
    let fill = gpui::Rgba {
        r: part,
        g: part,
        b: part,
        a,
    };
    let light = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let words = behind.map_or(dark, |b| {
        let seen = b.map(|c| light(c.mul_add(1. - a, part * a)));
        let seen = 0.2126 * seen[0] + 0.7152 * seen[1] + 0.0722 * seen[2] + 0.05;
        // As WCAG counts it: near-white and near-black words.
        let (white, black) = (0.95 / seen, seen / 0.06);
        let own = if dark { white } else { black };
        // The theme's own as long as they are read well.
        if own >= 6. { dark } else { white > black }
    });
    Glass { fill, dark: words }
}

/// What the panel drew of the window used last, to draw again when that changed.
#[derive(Clone, PartialEq)]
pub(crate) struct Shown {
    pub(crate) view: gpui::EntityId,
    pub(crate) pages: [bool; 3],
    pub(crate) workspace: Option<String>,
}
#[derive(Default)]
struct Followed(Option<Shown>);
impl Global for Followed {}

fn settings(cx: &App) -> Option<&Settings> {
    SettingsStore::try_global(cx).map(|s| &s.read(cx).settings)
}

/// Whether the sidebar is out of the windows, in its own.
pub(crate) fn on(cx: &App) -> bool {
    cfg!(windows) && settings(cx).is_some_and(|s| s.side_panel)
}
/// Whether the windows go without a sidebar.
pub(crate) fn takes_sidebar(cx: &App) -> bool {
    on(cx) && !OWN_TOO.load(Ordering::Relaxed)
}
/// Ctrl+B in a window while the panel is out.
pub(crate) fn toggle_own(cx: &mut App) {
    OWN_TOO.fetch_xor(true, Ordering::Relaxed);
    cx.refresh_windows();
}

/// What was asked for shows in a window's sidebar.
pub(crate) fn show_own(cx: &mut App) {
    if takes_sidebar(cx) {
        toggle_own(cx);
    }
}

pub(crate) fn window(cx: &App) -> Option<WindowHandle<SidePanel>> {
    cx.windows()
        .into_iter()
        .find_map(|w| w.downcast::<SidePanel>())
}
/// No window but the panel is open.
pub(crate) fn alone(cx: &App) -> bool {
    cx.windows()
        .iter()
        .all(|w| w.downcast::<SidePanel>().is_some())
}
/// The workspace in the panel, for what goes through every one there is.
pub(crate) fn workspace(cx: &App) -> Option<Entity<Workspace>> {
    window(cx).and_then(|w| w.read(cx).ok().map(|p| p.ws.clone()))
}

/// Opens, closes and places the panel as the settings say, now and whenever they change.
pub(crate) fn follow(cx: &mut App, services: &Services) {
    if !cfg!(windows) {
        return;
    }
    let store = SettingsStore::global(cx);
    let services = services.clone();
    let again = services.clone();
    let mut seen = None;
    cx.observe(&store, move |store, cx| {
        let now = Look::of(&store.read(cx).settings);
        if store.read(cx).loaded && seen != Some(now) {
            seen = Some(now);
            sync(cx, &services);
        }
    })
    .detach();
    cx.defer(move |cx| {
        if SettingsStore::global(cx).read(cx).loaded {
            sync(cx, &again);
        }
    });
}
#[derive(Clone, Copy, PartialEq)]
struct Look(bool, PanelAt, bool, f32, u32, u8);
impl Look {
    fn of(s: &Settings) -> Self {
        Self(
            s.side_panel,
            s.side_panel_at,
            s.side_panel_icons,
            s.side_panel_width,
            s.ui_scale,
            s.side_panel_clear,
        )
    }
}

fn sync(cx: &mut App, services: &Services) {
    let want = on(cx);
    match window(cx) {
        Some(open) if !want => {
            OWN_TOO.store(false, Ordering::Relaxed);
            let _ = open.update(cx, |_, window, _| window.remove_window());
        }
        Some(_) => place(cx),
        None if want => open(cx, services),
        None => {}
    }
    cx.refresh_windows();
}

fn open(cx: &mut App, services: &Services) {
    let bounds =
        WindowBounds::Windowed(gpui::Bounds::centered(None, size(width(cx), px(640.)), cx));
    let options = WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(TitlebarOptions {
            title: Some("Arke".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(crate::chrome::DECORATIONS),
        focus: false,
        show: false,
        is_minimizable: false,
        window_min_size: Some(least()),
        window_background: background(),
        ..Default::default()
    };
    let services = services.clone();
    let opened = cx.open_window(options, move |window, cx| {
        let ws = cx.new(|cx| {
            let home = crate::app_windows::home_folder();
            Workspace::for_panel(services, home, window, cx)
        });
        cx.new(|cx| SidePanel {
            _events: cx.observe(&ws, |_, _, cx| cx.notify()),
            behind: None,
            ws,
        })
    });
    if let Err(err) = opened {
        log::error!("cannot open the side panel: {err:#}");
        return;
    }
    start(cx);
}

/// The smallest it gets: a column of icons.
fn least() -> gpui::Size<gpui::Pixels> {
    // A little under it: Windows adds the invisible borders, and would push it off the screen.
    size(theme::rail_w() - px(8.), px(160.))
}

/// Gives the panel's window its own smallest size: a workspace asks for that of a whole window.
pub(crate) fn fit_least(window: &mut Window) {
    window.set_min_size(least());
}

/// How wide the settings make it, in logical pixels.
fn width(cx: &App) -> gpui::Pixels {
    match settings(cx) {
        Some(s) if !s.side_panel_icons => theme::panel_full_width(s.side_panel_width),
        _ => theme::rail_w(),
    }
}

#[cfg(windows)]
fn hold(at: PanelAt) -> native::Hold {
    match at {
        PanelAt::Left => native::Hold::Left,
        PanelAt::Right => native::Hold::Right,
        PanelAt::Free => native::Hold::Free,
    }
}
#[cfg(windows)]
fn handle(cx: &mut App) -> Option<crate::shell::WindowRef> {
    window(cx)?
        .update(cx, |_, window, _| crate::shell::window_ref(window))
        .ok()
        .flatten()
}

/// Makes the new window the panel's and shows it at its place. None of it while the app is
/// borrowed: Windows answers with messages the window handles at once.
#[cfg(windows)]
fn start(cx: &mut App) {
    let Some(window) = handle(cx) else { return };
    let (tx, rx) = flume::unbounded();
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            cx.update(|cx| happened(event, cx));
        }
    })
    .detach();
    let put = placing(cx, window);
    cx.foreground_executor()
        .spawn(async move {
            native::prepare(window, move |event| {
                let _ = tx.send(event);
            });
            put();
            native::show(window);
            put();
        })
        .detach();
    place(cx);
    // The windows of the session open at the same time.
    cx.spawn(async move |cx| {
        for wait in [400, 1200, 3000] {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait))
                .await;
            native::uncover(window);
        }
    })
    .detach();
}
#[cfg(not(windows))]
fn start(_: &mut App) {}

/// Puts the window where the settings say.
#[cfg(windows)]
fn placing(cx: &App, window: crate::shell::WindowRef) -> impl Fn() + 'static {
    let (at, place) = settings(cx).map_or((PanelAt::Left, None), |s| {
        (s.side_panel_at, s.side_panel_place)
    });
    let width = f32::from(width(cx));
    move || {
        // The main screen until it was anywhere.
        let [l, t, r, b] = place.unwrap_or([0, 120, 1, 840]);
        let px = (width * native::scale(window)).round() as i32;
        native::put(window, hold(at), (l, t, r, b), px);
    }
}
#[cfg(windows)]
fn place(cx: &mut App) {
    let Some(window) = handle(cx) else { return };
    let put = placing(cx, window);
    cx.spawn(async move |cx| {
        put();
        cx.update(|cx| {
            // What is past the edge may be another width now.
            if let Some(open) = self::window(cx) {
                let _ = open.update(cx, |_, window, _| window.refresh());
            }
            look_behind(cx);
        });
    })
    .detach();
}
/// Finds out how bright the desktop is behind the panel.
#[cfg(windows)]
fn look_behind(cx: &mut App) {
    let Some(at) = handle(cx).map(native::seen) else {
        return;
    };
    let read = cx
        .background_executor()
        .spawn(async move { native::behind(at) });
    cx.spawn(async move |cx| {
        let behind = read.await;
        cx.update(|cx| {
            if let Some(open) = window(cx) {
                let _ = open.update(cx, |panel, window, _| {
                    if panel.behind != behind {
                        panel.behind = behind;
                        window.refresh();
                    }
                });
            }
        });
    })
    .detach();
}
#[cfg(not(windows))]
fn place(_: &mut App) {}

/// The user moved or resized it, or the screens changed.
#[cfg(windows)]
fn happened(event: native::Event, cx: &mut App) {
    let store = SettingsStore::global(cx);
    let keep = |p: native::Place| Some([p.0, p.1, p.2, p.3]);
    match event {
        native::Event::Moved(at, p) => store.update(cx, |s, cx| {
            s.update(
                |s| {
                    s.side_panel_place = keep(p);
                    s.side_panel_at = match at {
                        native::Hold::Left => PanelAt::Left,
                        native::Hold::Right => PanelAt::Right,
                        native::Hold::Free => PanelAt::Free,
                    };
                },
                cx,
            );
        }),
        native::Event::Sized(p) => {
            let Some(scale) = handle(cx).map(native::scale) else {
                return;
            };
            let base = (p.2 - p.0) as f32 / scale * 100. / theme::scale_pct() as f32;
            store.update(cx, |s, cx| {
                s.update(
                    |s| {
                        s.side_panel_place = keep(p);
                        s.side_panel_icons = base < theme::SIDEBAR_COLLAPSE_BELOW;
                        if !s.side_panel_icons {
                            s.side_panel_width = base;
                        }
                    },
                    cx,
                );
            });
        }
        native::Event::Rearranged => {}
        native::Event::Picture => {
            look_behind(cx);
            return;
        }
    }
    // Also when nothing changed: let go near its edge it goes back there.
    place(cx);
}

/// Turns the panel on or off.
pub(crate) fn set(on: bool, cx: &mut App) {
    change(cx, |s| s.side_panel = on);
}
pub(crate) fn change(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    SettingsStore::global(cx).update(cx, |s, cx| s.update(f, cx));
}

/// Runs `f` on the window used last, or a new one: what was asked of the panel happens there.
/// `front`: it comes to the front, as what was asked for shows in it.
pub(crate) fn hand_on(
    services: &Services,
    front: bool,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let services = services.clone();
    cx.defer(move |cx| {
        let host = crate::app_windows::last_window_here(cx).or_else(|| {
            crate::app_windows::open_explorer_window(
                cx,
                &services,
                None,
                None,
                Instant::now(),
                None,
            )
        });
        let Some(host) = host else { return };
        let _ = host.update(cx, |ws, window, cx| {
            f(ws, window, cx);
            if front {
                crate::app_windows::bring_to_front(window, None);
            }
        });
        if front {
            cx.activate(true);
        }
    });
}

/// The window used last drew itself: the panel marks what it shows.
pub(crate) fn follow_window(shown: Shown, cx: &mut App) {
    if !on(cx) || cx.default_global::<Followed>().0.as_ref() == Some(&shown) {
        return;
    }
    cx.default_global::<Followed>().0 = Some(shown);
    cx.defer(|cx| {
        if let Some(ws) = workspace(cx) {
            ws.update(cx, |_, cx| cx.notify());
        }
    });
}

/// Says a tooltip beside the panel, which has no room for it. Gone with what is returned.
pub(crate) struct Beside(u32);
thread_local! {
    /// The words said last: older ones going away leave them.
    static SAID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
impl Beside {
    pub(crate) fn say(text: &str, window: &Window) -> Option<Self> {
        #[cfg(windows)]
        // Asked of the window: the words come on a timer, after another window may have drawn.
        if is(window) && !crate::workspace::tooltips_hidden(window) {
            native::show_tip(crate::shell::window_ref(window)?, text, theme::is_dark());
            SAID.set(SAID.get().wrapping_add(1));
            return Some(Self(SAID.get()));
        }
        let _ = (text, window);
        None
    }
}
impl Drop for Beside {
    fn drop(&mut self) {
        #[cfg(windows)]
        if SAID.get() == self.0 {
            native::hide_tip();
        }
    }
}

/// How much of the window lies past the left and the right edge of the screens.
#[cfg(windows)]
fn past(window: &Window) -> (gpui::Pixels, gpui::Pixels) {
    let (left, right) = native::past();
    let px = |v: i32| px(v as f32 / window.scale_factor());
    (px(left), px(right))
}
#[cfg(not(windows))]
fn past(_: &Window) -> (gpui::Pixels, gpui::Pixels) {
    (px(0.), px(0.))
}

impl SidePanel {
    fn glass(&self, cx: &App) -> Option<Glass> {
        let s = settings(cx).filter(|_| theme::mica())?;
        // Over other windows it keeps the body it needs for any of them.
        let clear = if s.side_panel_at == PanelAt::Free {
            s.side_panel_clear.min(Settings::default().side_panel_clear)
        } else {
            s.side_panel_clear
        };
        Some(glass(theme::chosen_dark(), clear, self.behind))
    }
}

impl Render for SidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fn here(window: &Window) {
            let (left, right) = past(window);
            theme::set_panel(Some(window.viewport_size().width - left - right));
        }
        here(window);
        let glass = self.glass(cx);
        theme::set_over(glass.map(|g| g.dark));
        let (left, right) = past(window);
        let rim = gpui::Rgba {
            r: 1.,
            g: 1.,
            b: 1.,
            a: if theme::chosen_dark() { 0.16 } else { 0.55 },
        };
        div()
            .size_full()
            .relative()
            .pl(left)
            .pr(right)
            .bg(glass.map_or_else(theme::frame, |g| g.fill))
            // Before anything handles the event: the sidebar's width is this window's there too.
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    |_, (), window, _| {
                        window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, _| {
                            if phase == gpui::DispatchPhase::Capture {
                                here(window);
                            }
                        });
                        window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, window, _| {
                            if phase == gpui::DispatchPhase::Capture {
                                here(window);
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .child(self.ws.clone())
            // The rim, as light falls on glass.
            .children(glass.filter(|g| g.fill.a < 1.).map(|_| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rim)
            }))
            // Drawn last: the colors are the windows' again.
            .child(
                gpui::canvas(|_, _, _| {}, |_, (), _, _| theme::set_over(None))
                    .absolute()
                    .size_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words turn light only where dark ones would be lost, and the other way round.
    #[test]
    fn words_follow_what_is_behind() {
        let words = |dark, clear, c: f32| glass(dark, clear, Some([c; 3])).dark;
        // With the body it has by default, dark words are read over anything.
        assert!(!words(false, 38, 0.0));
        assert!(!words(false, 38, 1.0));
        // Nearly clear, they depend on the picture.
        assert!(words(false, 90, 0.1));
        assert!(!words(false, 90, 0.8));
        assert!(words(true, 90, 0.1));
        assert!(!words(true, 90, 0.9));
        // Not known yet: the theme's.
        assert!(!glass(false, 90, None).dark);
        assert_eq!(glass(true, 0, None).fill.a, 1.);
    }
}
