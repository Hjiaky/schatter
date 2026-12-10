//! The rail: every server, its picture or initials, how many mentions wait
//! there, and a way to add one (`ServerRail.svelte`).

use rune::{Cursor, Cx, El, ScrollSpec, SurfaceFit, col, el, text};

use super::dialogs::AddServer;
use super::i18n::t;
use super::icons::icon_hover;
use super::parts::{self, Named, Reach, initials};
use super::theme::*;
use super::{Client, Dialog, Menu, MenuKind};
use crate::fetch::Wanted;
use crate::net::ConnStatus;

impl Client {
    /// The direct messages of every server, above the servers: the count
    /// of messages to us waiting there, or a dot for what is unread.
    fn dms_tile(&self) -> El {
        let th = &self.th;
        let active = self.dm_view;
        let metal = th.material == Material::Metal;
        let radius = if active { RADIUS_L } else { 22.0 };
        let mentions = super::total(self.servers.iter().map(super::Server::dm_mentions));
        let unread = self.servers.iter().any(|s| {
            s.state
                .as_ref()
                .is_some_and(|st| st.dms.iter().any(|d| !d.archived() && s.dm_unread(d)))
        });
        let tile = el()
            .size(H_CONTROL, H_CONTROL)
            .radius(radius)
            .clip_rounded(radius)
            .center()
            .hover_group()
            .fill(if active && !metal { th.accent } else { th.fill })
            .child(icon_hover(
                "chat",
                20.0,
                match (active, metal) {
                    (true, false) => th.on_accent,
                    (true, true) => th.text,
                    _ => th.text_2,
                },
                if active && !metal {
                    th.on_accent
                } else {
                    th.text
                },
            ));
        let mut tile = el()
            .key("rail-dms")
            .reachable()
            .cursor(Cursor::Pointer)
            .named(t("sidebar.section.directMessages"))
            // Beside the rail, not over the tile below.
            .help_side(rune::Side::Right)
            .child(tile);
        if active {
            tile = tile
                .current(rune::Current::Page)
                .children(super::material::metal(
                    super::material::Metal::Rim(2.5),
                    radius,
                    th,
                ));
        }
        if mentions > 0 {
            tile = tile.child(
                el().pin(None, None, Some(-4.0), Some(-4.0))
                    .padding(2.0)
                    .radius(H_COUNT / 2.0 + 2.0)
                    .border(2.0, th.surface_rail)
                    .child(parts::mentions(mentions, th)),
            );
        } else if unread && !active {
            tile = tile.child(unread_dot(th));
        }
        tile.on_press_tx(|s: &mut Client, tx| s.open_dms(tx))
    }

    pub(super) fn rail(&self, _cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let mut column = super::material::edge(
            // `<nav aria-label>` on the web: a landmark, which F6 goes to.
            col()
                .key("rail")
                .role("navigation")
                .label(t("sidebar.rail.servers"))
                .w(RAIL)
                .h_full()
                .fill(match th.material {
                    // The slab under the column is the rail.
                    Material::Metal => transparent(),
                    _ => th.surface_rail,
                }),
            super::material::Edge::Right,
            th,
        )
        .items_center()
        .gap(S2)
        .py(S2)
        .scroll(ScrollSpec::default());
        column = column
            .child(self.dms_tile())
            .child(el().w(24.0).h(2.0).radius(1.0).fill(th.fill));
        for s in &self.servers {
            let key = s.key.clone();
            let name = s.name();
            let ready = s.status == ConnStatus::Online;
            let mentions = s.channel_mentions();
            let unread = s.unread();
            let active = !self.dm_view && self.active.as_deref() == Some(key.as_str());
            let icon_hash = s.state.as_ref().and_then(|st| st.server.icon.clone());
            let picture = icon_hash.and_then(|hash| {
                self.picture(Wanted::Avatar {
                    server: key.clone(),
                    hash,
                })
            });
            let go = key.clone();
            let menu_key = key.clone();
            // The server in view is a square with round corners in the
            // accent, the others round; 40 pixels, so that the first stands
            // in line with the server's name beside it (the web client has
            // the same).
            let radius = if active { RADIUS_L } else { 22.0 };
            // Of metal, the server in view is told by its rim.
            let metal = th.material == Material::Metal;
            let mut tile = el()
                .size(H_CONTROL, H_CONTROL)
                .radius(radius)
                .clip_rounded(radius)
                .center()
                .fill(if active && !metal { th.accent } else { th.fill });
            if !ready {
                tile = tile.opacity(0.55);
            }
            tile = tile.child(match picture {
                Some(p) => el()
                    .size(H_CONTROL, H_CONTROL)
                    .pixels_fit(&p, SurfaceFit::Fit),
                None => text(initials(&name))
                    .font(weight(TEXT_S, MEDIUM))
                    .color(match (active, metal) {
                        (true, false) => th.on_accent,
                        (true, true) => th.text,
                        _ => th.text_2,
                    })
                    .nowrap(),
            });
            let mut server = el()
                .key(format!("server-{key}"))
                .reachable()
                .cursor(Cursor::Pointer)
                // Named by its name, not by what the tile shows (initials
                // or a picture), as the web's `aria-label`.
                .named(name)
                .help_side(rune::Side::Right)
                .child(tile);
            if active {
                server = server
                    .current(rune::Current::Page)
                    .children(super::material::metal(
                        super::material::Metal::Rim(2.5),
                        radius,
                        th,
                    ));
            }
            if mentions > 0 {
                // A ring in the rail's tone around the count, two pixels wide.
                server = server.child(
                    el().pin(None, None, Some(-4.0), Some(-4.0))
                        .padding(2.0)
                        .radius(H_COUNT / 2.0 + 2.0)
                        .border(2.0, th.surface_rail)
                        .child(parts::mentions(mentions, th)),
                );
            }
            if mentions == 0 && unread && (self.dm_view || !active) {
                server = server.child(unread_dot(th));
            }
            column = column.child(
                server
                    .on_press_tx(move |s: &mut Client, tx| s.open_server(go.clone(), tx))
                    .on_secondary_press(move |s: &mut Client, p, _tx| {
                        s.menu = Some(Menu {
                            at: Some((p.x, p.y)),
                            kind: MenuKind::Server(menu_key.clone()),
                        });
                    }),
            );
        }
        let column = column.child(
            el().key("add-server")
                .reachable()
                .size(H_CONTROL, H_CONTROL)
                .radius(H_CONTROL / 2.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(th.fill)
                .hover_group()
                .named(t("sidebar.addServer"))
                .help_side(rune::Side::Right)
                .child(icon_hover("plus", 18.0, th.text_3, th.text))
                .on_press_tx(|s: &mut Client, tx| {
                    let who = s.self_in_view().id.clone();
                    s.open(Dialog::AddServer(AddServer::new(&who)), tx);
                }),
        );
        // Of metal, the rail is a slab that stays where it is while the
        // servers on it scroll.
        match super::material::metal(super::material::Metal::Slab, 0.0, th) {
            Some(slab) => el().w(RAIL).h_full().child(slab).child(column),
            None => column,
        }
    }
}

/// What is unread on a tile, at its top right corner, as the web's `.dot`
/// (4 pixels in from either side).
fn unread_dot(th: &Theme) -> El {
    parts::dot(th).pin(None, Some(4.0), Some(4.0), None)
}
