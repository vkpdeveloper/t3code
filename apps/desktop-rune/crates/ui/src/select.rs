use std::rc::Rc;

use rune::{El, Tx};
use rune_kit::{Combobox, ControlSize, Placement, SelectAppearance};
pub use rune_kit::{ComboboxOption, SelectOption};
use t3_core::App;

use crate::field::FieldSize;
use crate::menu::grow_from_trigger;
use crate::state::{Ui, show};

type OptionLead = Box<dyn Fn(&ComboboxOption) -> Option<El>>;

type Choose = Rc<dyn Fn(&mut App, &str, &mut Tx)>;

/// A field that opens a short list. For long lists with a search field use [`SearchSelect`].
///
/// ```ignore
/// Select::new("theme", "Theme")
///     .option("system", "System")
///     .option("dark", "Dark")
///     .current(&theme)
///     .on_change(|app, id, tx| set_theme(app, id, tx))
///     .build(app)
/// ```
#[must_use]
pub struct Select {
    key: String,
    label: String,
    options: Vec<SelectOption>,
    current: Option<String>,
    placeholder: Option<String>,
    size: FieldSize,
    width: Option<f32>,
    inline: bool,
    disabled: bool,
    invalid: bool,
    choose: Option<Choose>,
}

impl Select {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            options: Vec::new(),
            current: None,
            placeholder: None,
            size: FieldSize::default(),
            width: Some(160.0),
            inline: false,
            disabled: false,
            invalid: false,
            choose: None,
        }
    }

    pub fn option(self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.item(SelectOption::new(id, label))
    }

    /// An option with a `.detail(..)`, `.group(..)` or `.disabled(..)` of its own.
    pub fn item(mut self, option: SelectOption) -> Self {
        self.options.push(option);
        self
    }

    pub fn items(mut self, options: impl IntoIterator<Item = SelectOption>) -> Self {
        self.options.extend(options);
        self
    }

    pub fn current(mut self, id: impl Into<String>) -> Self {
        self.current = Some(id.into());
        self
    }

    /// Shown when nothing is chosen, or when the chosen things disagree ("Mixed").
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    pub fn size(mut self, size: FieldSize) -> Self {
        self.size = size;
        self
    }

    /// 160 unless set.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn fill_width(mut self) -> Self {
        self.width = None;
        self
    }

    /// Text and a chevron with no box, for toolbars.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn on_change(mut self, choose: impl Fn(&mut App, &str, &mut Tx) + 'static) -> Self {
        self.choose = Some(Rc::new(choose));
        self
    }

    pub fn build(self, app: &App) -> El {
        let closed = rune_kit::SelectState::default();
        let state = app.get::<Ui>().selects.get(&self.key).unwrap_or(&closed);
        let key = self.key.clone();
        let height = self.size.height();
        let inline = self.inline;
        let inset = if matches!(self.size, FieldSize::Md | FieldSize::Lg) { 11.0 } else { 9.0 };
        let control =
            if self.size == FieldSize::Compact { ControlSize::Small } else { ControlSize::Large };
        let mut select = rune_kit::Select::options(self.key, self.options)
            .label(self.label)
            .current(self.current.as_deref())
            .open_state(state, move |app: &mut App| {
                app.get_mut::<Ui>().selects.entry(key.clone()).or_default()
            })
            .control_size(control)
            .match_trigger_width()
            .surface_fill(app.colors.overlay)
            .placement(Placement::BottomStart)
            .disabled(self.disabled)
            .invalid(self.invalid);
        select = if self.inline {
            select.appearance(SelectAppearance::Inline)
        } else {
            select.appearance(SelectAppearance::Field)
        };
        select = match self.width {
            Some(width) => select.width(width),
            None => select.fill(),
        };
        if let Some(text) = self.placeholder {
            select = select.placeholder(text);
        }
        if let Some(choose) = self.choose {
            select =
                select.on_choose(move |app: &mut App, id: &str, tx: &mut Tx| choose(app, id, tx));
        }
        show(app, Vec::new(), |layer| {
            let trigger = select.build(&app.kit, layer);
            grow_from_trigger(layer, Placement::BottomStart);
            let trigger = trigger.h(height).radius(8.0);
            if inline { trigger } else { trigger.px(inset) }
        })
    }
}

/// A select with a search field, for long lists: models, branches, projects, icons. Only the rows
/// in view are laid out.
#[must_use]
pub struct SearchSelect {
    key: String,
    label: String,
    options: Vec<ComboboxOption>,
    current: Option<String>,
    placeholder: String,
    search: String,
    empty: String,
    width: Option<f32>,
    menu_width: Option<f32>,
    trigger: Option<El>,
    lead: Option<OptionLead>,
    footer: Option<El>,
    disabled: bool,
    choose: Option<Choose>,
}

impl SearchSelect {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            options: Vec::new(),
            current: None,
            placeholder: "Select".into(),
            search: "Search".into(),
            empty: "No results".into(),
            width: None,
            menu_width: None,
            trigger: None,
            lead: None,
            footer: None,
            disabled: false,
            choose: None,
        }
    }

    /// `ComboboxOption::new(id, label)` with an optional `.detail(..)` and `.group(..)`.
    pub fn options(mut self, options: Vec<ComboboxOption>) -> Self {
        self.options = options;
        self
    }

    pub fn current(mut self, id: impl Into<String>) -> Self {
        self.current = Some(id.into());
        self
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    pub fn search_placeholder(mut self, text: impl Into<String>) -> Self {
        self.search = text.into();
        self
    }

    /// What the list says when nothing matches.
    pub fn empty(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// Fills its parent unless set.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The list's width when it should differ from the trigger's.
    pub fn list_width(mut self, width: f32) -> Self {
        self.menu_width = Some(width);
        self
    }

    /// Draws your own trigger, such as a [`crate::Button`], in place of the field.
    pub fn trigger(mut self, trigger: El) -> Self {
        self.trigger = Some(trigger);
        self
    }

    /// An icon before each row, made only for rows in view.
    pub fn lead(mut self, lead: impl Fn(&ComboboxOption) -> Option<El> + 'static) -> Self {
        self.lead = Some(Box::new(lead));
        self
    }

    /// Stays under the list as it scrolls.
    pub fn footer(mut self, footer: El) -> Self {
        self.footer = Some(footer);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, choose: impl Fn(&mut App, &str, &mut Tx) + 'static) -> Self {
        self.choose = Some(Rc::new(choose));
        self
    }

    pub fn build(self, app: &App) -> El {
        let closed = rune_kit::ComboboxState::default();
        let state = app.get::<Ui>().comboboxes.get(&self.key).unwrap_or(&closed);
        let key = self.key.clone();
        // The kit's own field is shorter than the app's.
        let chosen = self.options.iter().find(|option| self.current.as_ref() == Some(&option.id));
        let field = rune_kit::Select::new::<&str>(format!("{key}-value"), &[])
            .current_label(chosen.map(|option| option.label.clone()))
            .placeholder(self.placeholder.clone())
            .label(self.label.clone())
            .appearance(SelectAppearance::Field)
            .disabled(self.disabled);
        let field = match self.width {
            Some(width) => field.width(width),
            None => field.fill(),
        };
        let field = field.trigger(&app.kit).h(FieldSize::Md.height()).radius(8.0).px(11.0);
        let mut select = Combobox::new(self.key, state, &self.options, move |app: &mut App| {
            app.get_mut::<Ui>().comboboxes.entry(key.clone()).or_default()
        })
        .label(self.label)
        .current(self.current.as_deref())
        .placeholder(self.placeholder)
        .search_placeholder(self.search)
        .empty_message(self.empty)
        .max_height(320.0)
        .disabled(self.disabled);
        if self.trigger.is_none() {
            select = select.match_trigger_width();
        }
        if let Some(width) = self.menu_width {
            select = select.menu_width(width);
        }
        select = select.trigger(self.trigger.unwrap_or(field));
        if let Some(lead) = self.lead {
            select = select.option_leading(lead);
        }
        if let Some(footer) = self.footer {
            select = select.footer(footer);
        }
        if let Some(choose) = self.choose {
            select =
                select.on_choose(move |app: &mut App, id: &str, tx: &mut Tx| choose(app, id, tx));
        }
        show(app, Vec::new(), |layer| {
            let trigger = select.build(&app.kit, layer);
            grow_from_trigger(layer, Placement::BottomStart);
            trigger
        })
    }
}
