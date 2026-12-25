//! Text for people that is made on a background thread and translated when it is drawn.

use std::borrow::Cow;
use std::fmt;

use t3_core::App;
use t3_prefs::Arg;

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    text: Cow<'static, str>,
    values: Vec<(&'static str, String)>,
}

impl Message {
    /// `text` is the exact English source string, with `{name}` where [`Message::with`] fills in.
    pub const fn new(text: &'static str) -> Self {
        Self { text: Cow::Borrowed(text), values: Vec::new() }
    }

    /// Text that has no translation, such as what `ssh` printed.
    pub fn plain(text: impl Into<String>) -> Self {
        Self::new("{text}").with("text", text)
    }

    #[must_use]
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.values.push((name, value.into()));
        self
    }

    pub fn show(&self, app: &App) -> String {
        if self.text == "{text}" {
            return self.to_string();
        }
        let values: Vec<(&str, Arg)> =
            self.values.iter().map(|(name, value)| (*name, Arg::from(value.as_str()))).collect();
        t3_prefs::t(app, &self.text, &values)
    }
}

/// English, for logs and copied details.
impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = &*self.text;
        while let Some((before, after)) = rest.split_once('{') {
            f.write_str(before)?;
            let Some((name, tail)) = after.split_once('}') else {
                return write!(f, "{{{after}");
            };
            match self.values.iter().find(|(key, _)| *key == name) {
                Some((_, value)) => f.write_str(value)?,
                None => write!(f, "{{{name}}}")?,
            }
            rest = tail;
        }
        f.write_str(rest)
    }
}

impl From<&'static str> for Message {
    fn from(text: &'static str) -> Self {
        Self::new(text)
    }
}
