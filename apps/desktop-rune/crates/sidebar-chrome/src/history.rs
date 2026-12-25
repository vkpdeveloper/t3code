//! Where the person has been, so back and forward work as in a browser.

use rune::Tx;
use t3_core::intent::Navigate;
use t3_core::{App, Route};

const LIMIT: usize = 100;

pub struct History {
    visited: Vec<Route>,
    at: usize,
    /// The last home or thread, for leaving settings and pages however deep one went.
    main: Route,
}

impl History {
    fn new(start: Route) -> Self {
        Self { visited: vec![start], at: 0, main: Route::Home }
    }

    fn visit(&mut self, route: &Route) {
        if matches!(route, Route::Home | Route::Thread(_)) {
            self.main = route.clone();
        }
        // Setup screens are not places to come back to.
        if matches!(route, Route::Page("welcome" | "pair")) || self.visited[self.at] == *route {
            return;
        }
        self.visited.truncate(self.at + 1);
        self.visited.push(route.clone());
        if self.visited.len() > LIMIT {
            self.visited.remove(0);
        }
        self.at = self.visited.len() - 1;
    }

    /// Moves first, so the visit that follows finds itself already there.
    fn step(&mut self, forward: bool) -> Option<Route> {
        let to = if forward { self.at + 1 } else { self.at.checked_sub(1)? };
        let route = self.visited.get(to)?.clone();
        self.at = to;
        Some(route)
    }
}

pub fn register(app: &mut App) {
    app.insert(History::new(app.route.clone()));
    app.on::<Navigate>(|app, tx, Navigate(route)| {
        app.route = route.clone();
        app.get_mut::<History>().visit(route);
        tx.animated();
    });
    app.command("navigation.back", go_back);
    app.command("navigation.forward", go_forward);
}

pub fn can_go_back(app: &App) -> bool {
    app.get::<History>().at > 0
}

pub fn can_go_forward(app: &App) -> bool {
    let history = app.get::<History>();
    history.at + 1 < history.visited.len()
}

pub fn go_back(app: &mut App, tx: &mut Tx) {
    step(app, tx, false);
}

pub fn go_forward(app: &mut App, tx: &mut Tx) {
    step(app, tx, true);
}

fn step(app: &mut App, tx: &mut Tx, forward: bool) {
    if app.modal.is_some() {
        return app.close_modal(tx);
    }
    if let Some(route) = app.get_mut::<History>().step(forward) {
        app.emit(tx, Navigate(route));
    }
}

/// From settings or a page to the thread or home it was opened from.
pub fn leave_page(app: &mut App, tx: &mut Tx) {
    let main = app.get::<History>().main.clone();
    app.emit(tx, Navigate(main));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_and_choosing_elsewhere_drops_the_way_forward() {
        let mut history = History::new(Route::Home);
        for page in ["tasks", "tasks", "machines"] {
            history.visit(&Route::Page(page));
        }
        assert_eq!(history.step(true), None);
        for expected in [Route::Page("tasks"), Route::Home] {
            let route = history.step(false).unwrap();
            history.visit(&route);
            assert_eq!(route, expected);
        }
        assert_eq!(history.step(false), None);
        assert_eq!(history.step(true), Some(Route::Page("tasks")));
        history.visit(&Route::Page("pair"));
        history.visit(&Route::Settings("general"));
        assert_eq!(history.step(true), None);
        assert_eq!(history.step(false), Some(Route::Page("tasks")));
        assert_eq!(history.main, Route::Home);
    }
}
