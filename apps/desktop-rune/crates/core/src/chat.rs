use rune::Tx;

use crate::{App, Route, ThreadRef};

#[derive(Default)]
pub struct SideThread(pub Option<ThreadRef>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatPane {
    Main,
    Side,
}

/// State owned by each conversation in a window.
#[derive(Default)]
pub struct Panes<T> {
    pub main: T,
    pub side: T,
}

impl ChatPane {
    pub const SIDE_KEY: &str = "side-conversation";

    pub fn focused(tx: &Tx) -> Self {
        if tx.focus_within(Self::SIDE_KEY) { Self::Side } else { Self::Main }
    }

    pub fn of(app: &App, thread: &ThreadRef) -> Self {
        if Self::Side.thread(app) == Some(thread) { Self::Side } else { Self::Main }
    }

    pub fn thread(self, app: &App) -> Option<&ThreadRef> {
        match self {
            Self::Side => app.try_get::<SideThread>()?.0.as_ref(),
            Self::Main => match &app.route {
                Route::Thread(thread) => Some(thread),
                _ => None,
            },
        }
    }

    pub fn get<T: 'static>(self, app: &App) -> &T {
        let panes = app.get::<Panes<T>>();
        match self {
            Self::Main => &panes.main,
            Self::Side => &panes.side,
        }
    }

    pub fn get_mut<T: 'static>(self, app: &mut App) -> &mut T {
        let panes = app.get_mut::<Panes<T>>();
        match self {
            Self::Main => &mut panes.main,
            Self::Side => &mut panes.side,
        }
    }
}
