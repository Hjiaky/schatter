//! The rail: every server, its picture or initials, how many mentions wait
//! there, and a way to add one (`ServerRail.svelte`).

use gpui::{Context, IntoElement, MouseButton, SharedString, div, img, prelude::*, px};

use super::dialogs::AddServer;
use super::i18n::t;
use super::icons::icon_hover;
use super::parts::{self, initials, tip};
use super::theme::*;
use super::{Client, Dialog, Menu, MenuKind};
use crate::fetch::Wanted;
use crate::net::ConnStatus;

impl Client {
    pub(super) fn rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = theme(cx).clone();
        let mut column = div()
            .id("rail")
            .w(RAIL)
            .flex_none()
            .h_full()
            .bg(th.surface_rail)
            .flex()
            .flex_col()
            .items_center()
            .gap(S2)
            .py(S2)
            .overflow_y_scroll();
        let keys: Vec<String> = self.servers.iter().map(|s| s.key.clone()).collect();
        for key in keys {
            let Some(s) = self.server(&key) else { continue };
            let name = s.name();
            let ready = s.status == ConnStatus::Online;
            let mentions = s.mentions();
            let unread = s.unread();
            let active = self.active.as_deref() == Some(key.as_str());
            let icon_hash = s.state.as_ref().and_then(|st| st.server.icon.clone());
            let picture = icon_hash.and_then(|hash| {
                self.picture(Wanted::Avatar {
                    server: key.clone(),
                    hash,
                })
            });
            let go = key.clone();
            let menu_key = key.clone();
            // `.server`: a round button, on the fill while it is the one
            // in view or pointed at.
            let (fill, text) = (th.fill, th.text);
            let tile = div()
                .size(H_CONTROL)
                .rounded_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .when(active, |d| d.bg(fill))
                .text_color(if active { th.text } else { th.text_2 })
                .group_hover(SharedString::from(format!("server-{key}")), move |s| {
                    s.bg(fill).text_color(text)
                })
                .text_size(FS_S)
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(match picture {
                    Some(p) => img(p).size_full().into_any_element(),
                    None => div()
                        .when(!ready, |d| d.opacity(0.45))
                        .child(SharedString::from(initials(&name)))
                        .into_any_element(),
                });
            column = column.child(
                div()
                    .id(SharedString::from(format!("server-{key}")))
                    .group(SharedString::from(format!("server-{key}")))
                    .relative()
                    .cursor_pointer()
                    .tooltip(tip(name.clone()))
                    .child(tile)
                    .when(mentions > 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(-5.))
                                .bottom(px(-5.))
                                .rounded_full()
                                .border_2()
                                .border_color(th.surface_rail)
                                .child(parts::count(mentions, cx)),
                        )
                    })
                    .when(mentions == 0 && unread && !active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(4.))
                                .top(px(4.))
                                .child(parts::dot(cx)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(go.clone(), cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                            this.menu = Some(Menu {
                                at: Some(e.position),
                                kind: MenuKind::Server(menu_key.clone()),
                            });
                            cx.notify();
                        }),
                    ),
            );
        }
        let (fill, text) = (th.fill, th.text);
        column.child(
            div()
                .id("add-server")
                .group("add-server")
                .size(H_CONTROL)
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(th.text_3)
                .hover(move |s| s.bg(fill).text_color(text))
                .tooltip(tip(t("sidebar.addServer")))
                .child(icon_hover(
                    "plus",
                    px(18.),
                    th.text_3,
                    "add-server",
                    th.text,
                ))
                .on_click(cx.listener(|this, _, window, cx| {
                    let dialog = AddServer::new(window, cx);
                    this.open(Dialog::AddServer(dialog), cx);
                })),
        )
    }
}
