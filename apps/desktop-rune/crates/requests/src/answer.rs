//! Where a set of questions stands: the page, what is picked or typed on each, and what to send.
//! Nothing here draws or talks to a server.

use std::borrow::Cow;
use std::collections::HashMap;

use rune::TextEdit;
use serde_json::{Map, Value};
use t3_store::{Id, Question, QuestionOption};

/// What the person has answered to one question so far.
#[derive(Clone, Default)]
pub struct Draft {
    /// Option values, in the order they were picked.
    selected: Vec<String>,
    pub text: TextEdit,
    pub keys: crate::pasted::Keys,
}

impl Draft {
    fn new(question: &Question) -> Self {
        let text = question.initial_answer.clone().unwrap_or_default();
        Self { text: TextEdit::new(text), ..Self::default() }
    }

    pub fn has_text(&self) -> bool {
        !self.text.text.trim().is_empty()
    }
}

/// The value that answers with an option.
pub fn value(option: &QuestionOption) -> &str {
    option.value.as_deref().unwrap_or(&option.label)
}

pub fn takes_text(question: &Question) -> bool {
    question.allow_custom_answer != Some(false)
}

/// Provider values stay exact, spaces included. Only an option without one matches by its label.
fn offered(question: &Question, wanted: &str) -> Option<String> {
    if question.options.iter().any(|option| option.value.as_deref() == Some(wanted)) {
        return Some(wanted.to_owned());
    }
    let label = wanted.trim();
    let named = |option: &QuestionOption| option.value.is_none() && option.label.trim() == label;
    (!label.is_empty() && question.options.iter().any(named)).then(|| label.to_owned())
}

fn is_selected(question: &Question, draft: &Draft, option: &str) -> bool {
    if takes_text(question) && draft.has_text() {
        return false;
    }
    offered(question, option).is_some_and(|value| draft.selected.contains(&value))
}

/// What to send for one question, or none while it is unanswered.
fn resolve(question: &Question, draft: &Draft) -> Option<Value> {
    // Text cannot stand in for a required number of checked options.
    let needs_picks = question.multi_select
        && question.required == Some(true)
        && question.min_selections.is_some();
    let typed = match &question.initial_answer {
        _ if !takes_text(question) => None,
        // A prefilled answer goes back exactly as it was left, even when emptied.
        Some(_) => Some(draft.text.text.as_str()),
        None => Some(draft.text.text.trim()).filter(|text| !text.is_empty()),
    };
    if let Some(typed) = typed.filter(|text| !text.is_empty() && !needs_picks) {
        return Some(typed.into());
    }
    if question.required == Some(false) && question.options.is_empty() {
        return Some("".into());
    }
    let picked = &draft.selected;
    if !question.multi_select {
        return picked.first().map(String::as_str).or(typed).map(Value::from);
    }
    if picked.is_empty() {
        // Checking nothing answers "none of these" unless the provider requires a choice.
        let none = || (question.required != Some(true)).then(|| Value::Array(Vec::new()));
        return if needs_picks { None } else { typed.map(Value::from).or_else(none) };
    }
    let enough = picked.len() >= question.min_selections.unwrap_or(1) as usize;
    enough.then(|| picked.clone().into())
}

/// What picking an option leads to.
#[derive(Debug, PartialEq)]
pub struct Picked {
    /// The page is answered by this alone, so it can move on by itself.
    pub settles: bool,
    /// Text the pick replaced, which should not be lost.
    pub set_aside: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// The page still needs an answer.
    Stay,
    Next,
    Submit(Map<String, Value>),
}

#[derive(Clone, Default)]
pub struct Asking {
    page: usize,
    /// The last move went to an earlier page.
    pub backwards: bool,
    pub collapsed: bool,
    /// Counts what the person did, so a move that was planned earlier can tell it is outdated.
    pub turn: u64,
    drafts: HashMap<Id, Draft>,
}

impl Asking {
    pub fn page(&self, questions: &[Question]) -> usize {
        self.page.min(questions.len().saturating_sub(1))
    }

    pub fn current<'a>(&self, questions: &'a [Question]) -> Option<&'a Question> {
        questions.get(self.page(questions))
    }

    pub fn is_last(&self, questions: &[Question]) -> bool {
        self.page(questions) + 1 >= questions.len()
    }

    pub fn draft(&self, question: &Question) -> Cow<'_, Draft> {
        match self.drafts.get(&question.id) {
            Some(draft) => Cow::Borrowed(draft),
            None => Cow::Owned(Draft::new(question)),
        }
    }

    pub fn paste(&mut self, question: &Question, text: &str) -> bool {
        let draft = self.draft_mut(question);
        let Some(rest) = draft.keys.intercept(text) else { return false };
        if !rest.is_empty() || !draft.text.selected().is_empty() {
            draft.text.insert(&rest);
        }
        self.typed(question);
        true
    }

    pub fn existing(&self, question: &Question) -> Option<&Draft> {
        self.drafts.get(&question.id)
    }

    pub fn draft_mut(&mut self, question: &Question) -> &mut Draft {
        self.drafts.entry(question.id.clone()).or_insert_with(|| Draft::new(question))
    }

    pub fn is_selected(&self, question: &Question, option: &QuestionOption) -> bool {
        is_selected(question, &self.draft(question), value(option))
    }

    /// Picks an option, or lets go of it where several may be picked.
    pub fn pick(&mut self, question: &Question, option: &QuestionOption) -> Option<Picked> {
        let value = offered(question, value(option))?;
        self.turn += 1;
        let draft = self.draft_mut(question);
        let untouched = question.initial_answer.as_deref() == Some(&draft.text.text);
        let set_aside = (draft.has_text() && !untouched).then(|| draft.text.text.trim().to_owned());
        draft.text = TextEdit::default();
        if !question.multi_select {
            draft.selected = vec![value];
        } else if let Some(at) = draft.selected.iter().position(|it| *it == value) {
            draft.selected.remove(at);
        } else {
            draft.selected.push(value);
        }
        Some(Picked { settles: !question.multi_select, set_aside })
    }

    /// Call after each edit of the page's text. Typing lets go of the options.
    pub fn typed(&mut self, question: &Question) {
        self.turn += 1;
        let draft = self.draft_mut(question);
        if question.initial_answer.is_some() || draft.has_text() {
            draft.selected.clear();
        }
    }

    pub fn answers(&self, questions: &[Question]) -> Option<Map<String, Value>> {
        let mut answers = Map::new();
        for question in questions {
            let draft = self.draft(question);
            if !draft.keys.is_empty() {
                return None;
            }
            match resolve(question, &draft) {
                Some(answer) => {
                    answers.insert(question.id.to_string(), answer);
                }
                None if question.required == Some(false) => {}
                None => return None,
            }
        }
        Some(answers)
    }

    pub fn can_advance(&self, questions: &[Question]) -> bool {
        match self.current(questions) {
            _ if self.is_last(questions) => self.answers(questions).is_some(),
            Some(question) => self.answers(std::slice::from_ref(question)).is_some(),
            None => false,
        }
    }

    pub fn advance(&mut self, questions: &[Question]) -> Step {
        if questions.is_empty() || !self.can_advance(questions) {
            return Step::Stay;
        }
        self.turn += 1;
        if self.is_last(questions) {
            return self.answers(questions).map_or(Step::Stay, Step::Submit);
        }
        self.page = self.page(questions) + 1;
        self.backwards = false;
        Step::Next
    }

    pub fn back(&mut self, questions: &[Question]) -> bool {
        let page = self.page(questions);
        if page == 0 {
            return false;
        }
        self.turn += 1;
        self.page = page - 1;
        self.backwards = true;
        true
    }

    /// What was typed on any page, for when the questions go away without an answer.
    pub fn unsent_text(&self, questions: &[Question]) -> Option<String> {
        let typed = questions.iter().filter_map(|question| {
            let draft = self.drafts.get(&question.id)?;
            let untouched = question.initial_answer.as_deref() == Some(&draft.text.text);
            (draft.has_text() && !untouched).then(|| draft.text.text.trim())
        });
        let typed: Vec<&str> = typed.collect();
        (!typed.is_empty()).then(|| typed.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn question(id: &str, labels: &[&str]) -> Question {
        let option =
            |label: &&str| QuestionOption { label: label.to_string(), ..Default::default() };
        Question {
            id: id.into(),
            options: labels.iter().map(option).collect(),
            ..Question::default()
        }
    }

    fn write(asking: &mut Asking, question: &Question, text: &str) {
        asking.draft_mut(question).text = TextEdit::new(text);
        asking.typed(question);
    }

    fn sent(asking: &Asking, question: &Question) -> Option<Value> {
        asking.answers(std::slice::from_ref(question)).map(Value::Object)
    }

    #[test]
    fn one_choice_replaces_the_last_and_several_add_up() {
        let mut asking = Asking::default();
        let single = question("q", &["A", "B"]);
        assert_eq!(sent(&asking, &single), None);
        asking.pick(&single, &single.options[0]);
        assert!(asking.pick(&single, &single.options[1]).unwrap().settles);
        assert_eq!(sent(&asking, &single), Some(json!({ "q": "B" })));

        let several = Question { multi_select: true, ..question("m", &["A", "B", "C"]) };
        assert_eq!(sent(&asking, &several), Some(json!({ "m": [] })));
        for option in [2, 0, 1, 0] {
            assert!(!asking.pick(&several, &several.options[option]).unwrap().settles);
        }
        assert_eq!(sent(&asking, &several), Some(json!({ "m": ["C", "B"] })));
    }

    #[test]
    fn a_pasted_key_never_becomes_an_answer() {
        let mut asking = Asking::default();
        let q = Question { required: Some(false), ..question("q", &[]) };
        let pasted = format!("use this\nghp_{}", "aB3dEF".repeat(6));
        assert!(asking.paste(&q, &pasted));
        assert_eq!(asking.draft(&q).text.text.as_str(), "use this\n");
        assert_eq!(sent(&asking, &q), None);
    }

    #[test]
    fn text_and_options_take_each_others_place() {
        let mut asking = Asking::default();
        let q = question("q", &["A"]);
        asking.pick(&q, &q.options[0]);
        write(&mut asking, &q, "  ");
        assert!(asking.is_selected(&q, &q.options[0]), "blank text is no answer");
        write(&mut asking, &q, " neither ");
        assert!(!asking.is_selected(&q, &q.options[0]));
        assert_eq!(sent(&asking, &q), Some(json!({ "q": "neither" })));
        let picked = asking.pick(&q, &q.options[0]).unwrap();
        assert_eq!(picked.set_aside.as_deref(), Some("neither"));
        assert_eq!(sent(&asking, &q), Some(json!({ "q": "A" })));
    }

    #[test]
    fn a_required_number_of_choices_cannot_be_typed_away() {
        let mut asking = Asking::default();
        let q = Question {
            multi_select: true,
            required: Some(true),
            min_selections: Some(2),
            ..question("q", &["A", "B"])
        };
        write(&mut asking, &q, "both");
        assert_eq!(sent(&asking, &q), None);
        asking.pick(&q, &q.options[0]);
        assert_eq!(sent(&asking, &q), None);
        asking.pick(&q, &q.options[1]);
        assert_eq!(sent(&asking, &q), Some(json!({ "q": ["A", "B"] })));
    }

    #[test]
    fn values_go_out_exactly_and_optional_questions_can_be_skipped() {
        let mut asking = Asking::default();
        let mut q = question("q", &["Same", "Same"]);
        q.options[1].value = Some(" same ".into());
        asking.pick(&q, &q.options[1]);
        assert!(!asking.is_selected(&q, &q.options[0]));
        assert_eq!(sent(&asking, &q), Some(json!({ "q": " same " })));

        let skipped = Question { required: Some(false), ..question("s", &["A"]) };
        assert_eq!(sent(&asking, &skipped), Some(json!({})));
        let blank = Question { required: Some(false), ..question("b", &[]) };
        assert_eq!(sent(&asking, &blank), Some(json!({ "b": "" })));
    }

    #[test]
    fn a_prefilled_answer_counts_until_it_is_changed() {
        let mut asking = Asking::default();
        let q = Question { initial_answer: Some("main ".into()), ..question("q", &["dev"]) };
        assert_eq!(sent(&asking, &q), Some(json!({ "q": "main " })));
        assert_eq!(asking.pick(&q, &q.options[0]).unwrap().set_aside, None);
        assert_eq!(sent(&asking, &q), Some(json!({ "q": "dev" })));
        write(&mut asking, &q, "");
        assert_eq!(sent(&asking, &q), Some(json!({ "q": "" })));
    }

    #[test]
    fn pages_wait_for_an_answer_and_remember_it() {
        let questions = [question("a", &["1", "2"]), question("b", &[])];
        let mut asking = Asking::default();
        assert_eq!(asking.advance(&questions), Step::Stay);
        assert!(!asking.back(&questions));

        asking.pick(&questions[0], &questions[0].options[1]);
        assert_eq!(asking.advance(&questions), Step::Next);
        assert!(!asking.backwards);
        assert_eq!(asking.advance(&questions), Step::Stay);

        write(&mut asking, &questions[1], "later");
        assert!(asking.back(&questions));
        assert!(asking.backwards);
        assert!(asking.is_selected(&questions[0], &questions[0].options[1]));
        assert_eq!(asking.unsent_text(&questions).as_deref(), Some("later"));

        assert_eq!(asking.advance(&questions), Step::Next);
        let Step::Submit(answers) = asking.advance(&questions) else { panic!("not submitted") };
        assert_eq!(Value::Object(answers), json!({ "a": "2", "b": "later" }));
    }

    #[test]
    fn anything_done_since_outdates_a_planned_move() {
        let questions = [question("a", &["1", "2"]), question("b", &["3"])];
        let mut asking = Asking::default();
        let mut last = asking.turn;
        let mut moved = |asking: &Asking| std::mem::replace(&mut last, asking.turn) != asking.turn;
        asking.pick(&questions[0], &questions[0].options[0]);
        assert!(moved(&asking));
        asking.pick(&questions[0], &questions[0].options[0]);
        assert!(moved(&asking));
        asking.advance(&questions);
        assert!(moved(&asking));
        asking.back(&questions);
        assert!(moved(&asking));
        write(&mut asking, &questions[0], "x");
        assert!(moved(&asking));
    }
}
