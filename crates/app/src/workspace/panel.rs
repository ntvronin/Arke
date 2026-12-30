// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The workspace in the sidebar's own window (`crate::side_panel`): it draws its sidebar and
//! nothing else, and hands on what opens something to the window used last.

use std::path::PathBuf;
use std::time::Instant;

use gpui::{AnyElement, App, Context, Entity, SharedString, Window, div, prelude::*};

use super::Workspace;
use super::sidebar::SidebarAction;
use crate::explorer::{Explorer, Services};
use crate::settings::{PanelAt, SettingsStore};
use crate::side_panel::{self, Shown};
use crate::theme::{self, UiFont as _};

impl Workspace {
    pub(crate) fn for_panel(
        services: Services,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(
            services,
            folder,
            false,
            None,
            None,
            Instant::now(),
            window,
            cx,
        );
        this.panel = true;
        side_panel::fit_least(window);
        // Made as any window is, it asked for the material of those.
        window.set_background_appearance(side_panel::background());
        this
    }

    /// Does `f` in the window used last instead of here.
    pub(super) fn hand_on(
        &self,
        front: bool,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        side_panel::hand_on(&self.services, front, cx, f);
    }

    /// Whether a row of the sidebar's menus is about what a window shows or asks there. The others
    /// change the sidebar itself, or need no window.
    pub(super) const fn is_the_windows(action: &SidebarAction) -> bool {
        use SidebarAction as A;
        !matches!(
            action,
            A::MoreOptions(_)
                | A::GroupsFor(_)
                | A::MoveToList(_)
                | A::MoveToTiles(_)
                | A::MoveToGroup { .. }
                | A::NewGroup(_)
                | A::RenameGroup(_)
                | A::FavoritesAsList(_)
                | A::RenamePlace(_)
                | A::RenameFavorite(_)
                | A::RenameFolder(_)
                | A::ResetIcon(_)
                | A::HidePlace(_)
                | A::Layout(_)
                | A::ToggleFollow(_)
                | A::SetSidebarPeek(_)
                | A::SetPanel(_)
                | A::PanelAt { .. }
                | A::PanelIcons(_)
                | A::CopyPath(_)
                | A::CopyItem(_)
                | A::Properties(..)
                | A::OpenTerminal(_)
                | A::OpenInExplorer(_)
                | A::OpenInNewWindow(_)
                | A::WorkspaceWindow(_)
                | A::WorkspaceFirst { .. }
        )
    }

    /// The list files dropped here go through: the panel's own is not seen, nor what it asks.
    pub(crate) fn view_for_drops(&self, cx: &App) -> Entity<Explorer> {
        if !self.panel {
            return self.active_view().clone();
        }
        crate::app_windows::last_window(cx)
            .and_then(|w| w.read(cx).ok().map(|ws| ws.active_view().clone()))
            .unwrap_or_else(|| self.active_view().clone())
    }

    /// The window drew what it shows: the panel marks the folder, if this is the window used last.
    pub(super) fn tell_panel(&self, cx: &mut Context<Self>) {
        if !side_panel::on(cx) {
            return;
        }
        let shown = Shown {
            view: self.active_view().entity_id(),
            pages: [self.home_open(), self.recycle_open(), self.settings_open()],
            workspace: self.shown_workspace_name(cx),
        };
        let here = cx.entity_id();
        App::defer(cx, move |cx| {
            let last = crate::app_windows::last_window(cx).and_then(|w| w.entity(cx).ok());
            if last.is_some_and(|w| w.entity_id() == here) {
                side_panel::follow_window(shown, cx);
            }
        });
    }

    /// The rows of the sidebar's menus about its own window.
    pub(super) fn panel_rows(cx: &App) -> Vec<(SharedString, SidebarAction)> {
        if !cfg!(windows) {
            return Vec::new();
        }
        let Some(store) = SettingsStore::try_global(cx) else {
            return Vec::new();
        };
        let s = &store.read(cx).settings;
        let row = |text: std::borrow::Cow<'_, str>, action| (text.to_string().into(), action);
        if !s.side_panel {
            return vec![row(t!("panel.out"), SidebarAction::SetPanel(true))];
        }
        let at = |at| SidebarAction::PanelAt {
            at,
            now: s.side_panel_at == at,
        };
        vec![
            row(t!("panel.left"), at(PanelAt::Left)),
            row(t!("panel.right"), at(PanelAt::Right)),
            row(t!("panel.free"), at(PanelAt::Free)),
            row(
                t!("panel.icons"),
                SidebarAction::PanelIcons(s.side_panel_icons),
            ),
            row(t!("panel.back"), SidebarAction::SetPanel(false)),
        ]
    }

    pub(super) fn render_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.last_viewport_width = window.viewport_size().width;
        self.drop_stale_menu();
        let place_menu = self.render_place_menu(cx);
        super::tooltips::note_menu_open(window, self.menu.is_some() || place_menu.is_some());
        let menu = self.render_sidebar_menu(window, cx);
        {
            let sidebar = self.sidebar.read(cx);
            sidebar.keys.focused.set(sidebar.focus.is_focused(window));
        }
        self.after_drag(window, cx);
        self.sidebar.update(cx, |s, cx| {
            s.favorite_drag.frame();
            s.pin_target.update(window, cx);
        });
        // The folder the window used last shows is the one marked, with its drives and folders.
        let mut props = self.sidebar_props(cx);
        if let Some(host) = crate::app_windows::last_window(cx)
            && let Ok(ws) = host.read(cx)
        {
            props.view = Some(ws.active_view().clone());
            props.home_open = ws.home_open();
            props.recycle_open = ws.recycle_open();
            props.settings_open = ws.settings_open();
            props.workspace_name = ws.shown_workspace_name(cx);
        }
        self.sidebar.update(cx, |s, cx| s.set_props(props, cx));
        div()
            .id("side-panel")
            .key_context("Workspace")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme::text())
            .ui_font()
            .text_size(theme::fs_14())
            .child(self.held_buttons.watch())
            .child(self.touch_hold.watch())
            .children(super::grain::frame_layer())
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::sidebar_toggle_row))
            .on_action(cx.listener(Self::sidebar_extend_up))
            .on_action(cx.listener(Self::sidebar_extend_down))
            .on_action(cx.listener(Self::sidebar_select_all))
            .on_action(cx.listener(Self::sidebar_take_off))
            .on_modifiers_changed(|_, window, cx| {
                crate::explorer::keys_changed_mid_drag(window, cx);
            })
            .child(self.render_grip(cx))
            .child(
                div()
                    .id("sidebar-column")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(self.sidebar.clone()),
            )
            .child(Self::watch_pointer_exit(cx))
            .children(self.render_drag_out_watch(cx))
            .children(Self::render_drag_end_watch(cx))
            .children(menu)
            .children(place_menu)
            .into_any_element()
    }

    /// What the panel is dragged by, over the sidebar: its column of icons has no empty row.
    /// A right click there is the panel's menu.
    fn render_grip(&self, cx: &mut Context<Self>) -> AnyElement {
        super::drag_area("panel-grip", cx)
            .debug_selector(|| "panel-grip".to_owned())
            .flex_none()
            .w_full()
            .h(theme::s_16())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(theme::s_24())
                    .h(theme::s_4())
                    .rounded(theme::s_2())
                    .bg(theme::line_strong()),
            )
            .into_any_element()
    }
}
