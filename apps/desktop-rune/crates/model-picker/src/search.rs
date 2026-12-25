//! Finds models by any of their names, forgiving about gaps in what was typed.

/// The texts a model can be found by, the most telling first.
pub struct Fields<'a> {
    pub name: &'a str,
    pub short_name: &'a str,
    pub service: &'a str,
    pub driver: &'a str,
    pub provider: &'a str,
    pub slug: &'a str,
    pub is_favorite: bool,
}

/// How well a model answers the query; lower is better, none is no answer.
pub fn score(query: &str, model: &Fields) -> Option<i32> {
    let query = query.trim().to_lowercase();
    let lower = |text: &str| text.to_lowercase();
    let (name, short, slug) = (lower(model.name), lower(model.short_name), lower(model.slug));
    let favorite = if model.is_favorite { 24 } else { 0 };
    if [&name, &short, &slug].into_iter().any(|it| *it == query) {
        return Some(-1000 - favorite);
    }
    let (service, driver, provider) =
        (lower(model.service), lower(model.driver), lower(model.provider));
    let together = [&provider, &service, &name].map(String::as_str).join(" ");
    let fields = [name, short, service, driver, provider, together, slug];
    let mut total = 0;
    for token in query.split_whitespace() {
        let direct = fields
            .iter()
            .enumerate()
            .find_map(|(slot, field)| Some(slot as i32 * 10 + direct(token, field)?));
        let best = direct.or_else(|| {
            let loose = fields.iter().enumerate();
            let scored = loose
                .filter_map(|(slot, field)| Some(100 + slot as i32 * 10 + fuzzy(token, field)?));
            scored.min()
        });
        total += best?;
    }
    Some(total - favorite)
}

fn direct(token: &str, field: &str) -> Option<i32> {
    if field == token {
        return Some(0);
    }
    if field.starts_with(token) {
        return Some(2);
    }
    let starts_word = |(at, _): (usize, &str)| field[..at].ends_with([' ', '-', '_', '/']);
    if field.match_indices(token).any(starts_word) {
        return Some(4);
    }
    field.contains(token).then_some(6)
}

/// All letters in order, cheaper the closer together they stand.
fn fuzzy(token: &str, field: &str) -> Option<i32> {
    if token.chars().count() < 3 {
        return None;
    }
    let mut letters = field.chars().enumerate();
    let mut last: Option<usize> = None;
    let (mut first, mut gaps) = (0, 0);
    for wanted in token.chars() {
        let (at, _) = letters.find(|(_, letter)| *letter == wanted)?;
        match last {
            None => first = at,
            Some(last) => gaps += at - last - 1,
        }
        last = Some(at);
    }
    Some((gaps * 3 + last? + 1 - first) as i32)
}
