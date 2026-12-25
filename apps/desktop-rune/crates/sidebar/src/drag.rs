//! Dragging a thread or a group: where it would land, and the commands a drop sends.

use rune::{Drag, Phase, Picked, Tx};
use t3_core::{App, ThreadRef};
use t3_prefs::client::{self, ProjectSort};
use t3_store::{self as store, Id, Store, ThreadGroup, Timestamp};

use crate::actions::{self, or_toast};
use crate::list::{Kind, List, Section};
use crate::state::{self, LIST, Sidebar};
use crate::{order, select};

/// Pointer travel that turns a press into a drag.
const START: f32 = 6.0;

/// What is being dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Lift {
    pub threads: Vec<ThreadRef>,
    /// The whole group moves.
    pub group: Option<Id>,
    pub from: Section,
}

/// Where it would land.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub section: Section,
    /// The group it would join.
    pub group: Option<Id>,
    /// Before or, when true, after this thread. The top of the section when None.
    pub beside: Option<(ThreadRef, bool)>,
}

impl Place {
    /// Settling only marks its header; the rows stay as they are until the drop.
    pub fn moves_rows(&self) -> bool {
        matches!(self.section, Section::Pinned | Section::Active)
    }
}

pub struct Dragging {
    /// The row's key, which keeps its place in the list while a copy follows the pointer.
    pub key: String,
    /// None until the pointer has moved far enough.
    pub lift: Option<Lift>,
    pub place: Option<Place>,
    /// The project folder being moved, and the one it would sit before or, when true, after.
    folder: Option<(String, Option<(String, bool)>)>,
    /// The copy's top left corner and size, in window points.
    pub at: [f32; 2],
    pub size: [f32; 2],
    grab: [f32; 2],
}

impl Dragging {
    pub fn has_begun(&self) -> bool {
        self.lift.is_some() || self.folder.is_some()
    }

    pub fn folder_move(&self) -> Option<(&String, &(String, bool))> {
        let (folder, beside) = self.folder.as_ref()?;
        Some((folder, beside.as_ref()?))
    }

    pub fn shown(&self) -> Option<(&Lift, Option<&Place>)> {
        Some((self.lift.as_ref()?, self.place.as_ref()))
    }
}

/// Put on each row, so the row under the pointer can be found.
pub struct RowTag(pub String);

/// The drag in progress, once it has begun.
pub fn active(app: &App) -> Option<&Dragging> {
    app.get::<Sidebar>().drag.as_ref().filter(|drag| drag.has_begun())
}

pub fn on_drag(app: &mut App, tx: &mut Tx, key: &str, drag: &Drag) {
    match drag.phase {
        Phase::Down => {
            app.get_mut::<Sidebar>().drag = Some(Dragging {
                key: key.to_owned(),
                lift: None,
                place: None,
                folder: None,
                at: [drag.window[0] - drag.x, drag.window[1] - drag.y],
                size: [drag.w, drag.h],
                grab: [drag.x, drag.y],
            });
            tx.live_only();
        }
        Phase::Move => on_move(app, tx, drag),
        Phase::Up if drag.cancelled() => cancel(app, tx),
        Phase::Up => finish(app, tx),
    }
}

fn on_move(app: &mut App, tx: &mut Tx, drag: &Drag) {
    let begun = active(app).is_some();
    if !begun && drag.dx.hypot(drag.dy) < START {
        return tx.live_only();
    }
    if !begun {
        let Some(key) = app.get::<Sidebar>().drag.as_ref().map(|drag| drag.key.clone()) else {
            return tx.live_only();
        };
        let list = state::list(app);
        let folder = match list.row(&key).map(|row| &row.kind) {
            Some(Kind::Folder(folder)) if sorts_by_hand(app) => Some((folder.key.clone(), None)),
            _ => None,
        };
        let lift = lift(&list, &key);
        if lift.is_none() && folder.is_none() {
            app.get_mut::<Sidebar>().drag = None;
            return tx.live_only();
        }
        select::clear(app);
        app.get_mut::<Sidebar>().touch();
        tx.animated();
        let Some(dragging) = &mut app.get_mut::<Sidebar>().drag else { return };
        (dragging.lift, dragging.folder) = (lift, folder);
    }
    let Some(dragging) = &mut app.get_mut::<Sidebar>().drag else { return };
    let [x, y] = drag.window;
    dragging.at = [x - dragging.grab[0], y - dragging.grab[1]];
    tx.elements_at_in(LIST, x, y, aim);
}

fn sorts_by_hand(app: &App) -> bool {
    client::settings(app).sidebar_project_sort_order == ProjectSort::Manual
}

fn lift(list: &List, key: &str) -> Option<Lift> {
    match &list.row(key)?.kind {
        Kind::Thread { thread, section, .. } => {
            Some(Lift { threads: vec![thread.clone()], group: None, from: *section })
        }
        Kind::Group(group) => Some(Lift {
            threads: group.members.clone(),
            group: Some(group.id.clone()),
            from: group.section,
        }),
        _ => None,
    }
}

/// Turns the row under the pointer into a place. Over a gap the last place stays.
fn aim(app: &mut App, picked: Vec<Picked>, tx: &mut Tx) {
    let Some(dragging) = active(app) else {
        return tx.live_only();
    };
    let hit = picked.iter().find_map(|hit| Some((hit.data::<RowTag>()?, hit.rect())));
    let Some((RowTag(key), [_, top, _, height])) = hit else {
        return tx.live_only();
    };
    let below = dragging.at[1] + dragging.grab[1] > top + height / 2.0;
    let list = state::list(app);
    let (mut place, mut folder) = (dragging.place.clone(), dragging.folder.clone());
    match (&dragging.lift, &mut folder) {
        (Some(lift), _) => place = place_at(&list, lift, key, below).or(place),
        (None, Some((moved, beside))) => {
            *beside = folder_at(&list, moved, key, below).or(beside.take());
        }
        (None, None) => {}
    }
    let sidebar = app.get_mut::<Sidebar>();
    let Some(dragging) = &mut sidebar.drag else { return };
    if dragging.place == place && dragging.folder == folder {
        return tx.live_only();
    }
    (dragging.place, dragging.folder) = (place, folder);
    sidebar.touch();
    tx.animated();
}

/// The folder beside which a moved one lands when it is over the row `key`.
fn folder_at(list: &List, moved: &str, key: &str, below: bool) -> Option<(String, bool)> {
    let at = list.position(key)?;
    let mut above = list.rows[..=at].iter().rev();
    let over = above.find_map(|row| match &row.kind {
        Kind::Folder(folder) => Some(folder),
        _ => None,
    })?;
    // Over the threads of a folder, the drop goes after it.
    let after = below || list.rows[at].key != crate::list::folder_key(&over.key);
    (over.key != moved).then(|| (over.key.clone(), after))
}

/// `below` is the lower half of the row. None where nothing can be dropped, or over the dragged
/// row itself.
pub fn place_at(list: &List, lift: &Lift, key: &str, below: bool) -> Option<Place> {
    let top = |section| Place { section, group: None, beside: None };
    let place = match &list.row(key)?.kind {
        Kind::Thread { thread, .. } if lift.threads.contains(thread) => return None,
        Kind::Thread { section: Section::Settled, .. } => top(Section::Settled),
        Kind::Thread { section: Section::Working | Section::Snoozed, .. } => return None,
        Kind::Thread { section: Section::Active, .. } if list.in_folders => top(Section::Active),
        Kind::Thread { thread, section, group } => {
            let group = group.clone().filter(|_| lift.group.is_none());
            Place { section: *section, group, beside: Some((thread.clone(), below)) }
        }
        Kind::Group(group) if lift.group.as_ref() == Some(&group.id) => return None,
        Kind::Group(group) => match group.section {
            Section::Settled => top(Section::Settled),
            Section::Working | Section::Snoozed => return None,
            section if below && group.open && lift.group.is_none() => {
                Place { section, group: Some(group.id.clone()), beside: None }
            }
            section => {
                let near = if below { group.members.last() } else { group.members.first() };
                Place { section, group: None, beside: near.map(|near| (near.clone(), below)) }
            }
        },
        Kind::Marker(section) | Kind::Shelf { section, .. } => match section {
            Section::Working | Section::Snoozed => return None,
            section => top(*section),
        },
        Kind::MoreSettled(_) => top(Section::Settled),
        Kind::Folder(_) | Kind::MoreInFolder { .. } => top(Section::Active),
    };
    // A group is dragged by its heading, and only within its own section.
    let allowed = match (&lift.group, lift.from) {
        (Some(_), from) => place.section == from,
        // It would go straight back to the shelf while it works.
        (None, Section::Working) => place.section != Section::Active,
        (None, Section::Active) => place.section != Section::Active || !list.in_folders,
        _ => true,
    };
    allowed.then_some(place)
}

fn cancel(app: &mut App, tx: &mut Tx) {
    let sidebar = app.get_mut::<Sidebar>();
    sidebar.drag = None;
    sidebar.touch();
    tx.animated();
}

fn finish(app: &mut App, tx: &mut Tx) {
    let Some(dragging) = active(app) else {
        return cancel(app, tx);
    };
    if dragging.folder_move().is_some() {
        return finish_folder(app, tx);
    }
    let Some((lift, place)) = dragging.lift.clone().map(|lift| (lift, dragging.place.clone()))
    else {
        return cancel(app, tx);
    };
    let dropped = state::list(app);
    let rest = state::list_at_rest(app);
    cancel(app, tx);
    let Some(place) = place else {
        return;
    };
    if place.section == Section::Settled {
        if lift.from != Section::Settled {
            actions::settle(app, tx, &lift.threads);
        }
        return;
    }
    let section = place.section;
    let was_in = group_of(app, &lift.threads[0]);
    // A lone thread leaves its group when it lands outside it.
    let joins = if lift.group.is_some() { was_in.clone() } else { place.group.clone() };
    if dropped.section(section) == rest.section(section) && joins == was_in {
        return;
    }
    // Read before the moves change it.
    let group = joins.as_deref().and_then(|id| group_info(app, id));
    if lift.from != section {
        leave(app, tx, &lift, section);
    }
    if section != Section::Active || !dropped.in_folders {
        write_order(app, tx, section, &lift, &dropped, &rest);
    }
    if joins != was_in {
        for thread in &lift.threads {
            let done = or_toast("Failed to update the thread group");
            store::set_group(app, tx, thread, group.clone(), done);
        }
    }
}

fn finish_folder(app: &mut App, tx: &mut Tx) {
    let list = state::list(app);
    let scope = t3_sidebar_chrome::scope(app);
    let shown = list.rows.iter().filter_map(|row| match &row.kind {
        Kind::Folder(folder) => scope.groups.iter().find(|group| group.key == folder.key),
        _ => None,
    });
    let shown: Vec<_> = shown.collect();
    let is_shown = |key: &str| shown.iter().any(|group| group.key == key);
    let others = scope.groups.iter().filter(|group| !is_shown(&group.key));
    let groups = shown.iter().copied().chain(others);
    let order = groups.flat_map(|group| &group.members).map(|member| member.key.clone()).collect();
    cancel(app, tx);
    t3_sidebar_chrome::set_project_order(app, tx, order);
}

fn leave(app: &mut App, tx: &mut Tx, lift: &Lift, to: Section) {
    // Pinning already wakes and reopens.
    if to == Section::Pinned {
        return;
    }
    for thread in &lift.threads {
        match lift.from {
            Section::Pinned => {
                store::unpin(app, tx, thread, or_toast("Failed to unpin thread"));
            }
            Section::Settled => {
                store::unsettle(app, tx, thread, or_toast("Failed to un-settle thread"));
            }
            Section::Snoozed => {
                store::unsnooze(app, tx, thread, or_toast("Failed to wake thread"));
            }
            Section::Active | Section::Working => {}
        }
    }
}

fn write_order(
    app: &mut App,
    tx: &mut Tx,
    section: Section,
    lift: &Lift,
    dropped: &List,
    rest: &List,
) {
    let pinning = section == Section::Pinned;
    // Active members of a pinned group show there without a pin of their own.
    let is_ordered = |thread: &&ThreadRef| {
        !pinning
            || actions::is_pinned(app, thread)
            || (lift.group.is_none() && lift.threads.contains(thread))
    };
    let ids: Vec<ThreadRef> = dropped.section(section).iter().filter(is_ordered).cloned().collect();
    let moved: Vec<ThreadRef> = lift.threads.iter().filter(is_ordered).cloned().collect();
    let (keys, top) = match pinning {
        true => (&rest.pin_keys, None),
        false => (&rest.active_keys, Some(order::active_at(Timestamp::now().0))),
    };
    for (thread, key) in order::plan_move(&ids, keys, &moved, top.as_deref()) {
        if !pinning {
            let done = or_toast("Failed to reorder active threads");
            store::reorder_active(app, tx, &thread, &key, done);
        } else if actions::is_pinned(app, &thread) {
            let done = or_toast("Failed to reorder pinned threads");
            store::reorder_pinned(app, tx, &thread, &key, done);
        } else {
            store::pin(app, tx, &thread, Some(&key), or_toast("Failed to pin thread"));
        }
    }
}

fn group_of(app: &App, thread: &ThreadRef) -> Option<Id> {
    app.get::<Store>().thread(thread)?.group.as_ref().map(|group| group.id.clone())
}

/// A group as its members describe it, with the icon from whichever has one.
pub fn group_info(app: &App, id: &str) -> Option<ThreadGroup> {
    let members = || {
        let groups = app.get::<Store>().threads().filter_map(|(_, thread)| thread.group.as_ref());
        groups.filter(|group| &*group.id == id)
    };
    let mut group = members().next()?.clone();
    group.icon = members().find_map(|group| group.icon.clone());
    Some(group)
}
