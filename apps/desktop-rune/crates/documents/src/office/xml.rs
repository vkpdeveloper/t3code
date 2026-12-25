//! A small tree over an XML part, with prefixes dropped from its names.

use std::borrow::Cow;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

const DEPTH: usize = 400;
const NODES: usize = 1_500_000;

#[derive(Debug)]
pub enum Node<'a> {
    Text(Cow<'a, str>),
    Element(Element<'a>),
}

#[derive(Debug, Default)]
pub struct Element<'a> {
    pub name: Cow<'a, str>,
    attributes: Vec<(String, String)>,
    pub nodes: Vec<Node<'a>>,
}

impl<'a> Element<'a> {
    /// The same tree, free of the text it was read from.
    pub fn into_owned(self) -> Element<'static> {
        let node = |node| match node {
            Node::Text(text) => Node::Text(Cow::Owned(text.into_owned())),
            Node::Element(element) => Node::Element(element.into_owned()),
        };
        Element {
            name: Cow::Owned(self.name.into_owned()),
            attributes: self.attributes,
            nodes: self.nodes.into_iter().map(node).collect(),
        }
    }

    /// An attribute by its name without a prefix.
    pub fn get(&self, name: &str) -> Option<&str> {
        let same = |(key, _): &&(String, String)| {
            key.rsplit(':').next().is_some_and(|local| local == name)
        };
        self.attributes.iter().find(same).map(|(_, value)| value.as_str())
    }

    /// An attribute by its whole name, where two differ only in their prefix.
    pub fn exact(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?.parse().ok().filter(|number: &f32| number.is_finite())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element<'a>> {
        self.nodes.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub fn all(&self, name: &str) -> impl Iterator<Item = &Element<'a>> {
        self.elements().filter(move |child| child.name == name)
    }

    pub fn child(&self, name: &str) -> Option<&Element<'a>> {
        self.elements().find(|child| child.name == name)
    }

    /// A child of a child, and so on down.
    pub fn at(&self, path: &[&str]) -> Option<&Element<'a>> {
        path.iter().try_fold(self, |element, name| element.child(name))
    }

    /// The first element of this name anywhere inside.
    pub fn find(&self, name: &str) -> Option<&Element<'a>> {
        self.elements().find_map(
            |child| {
                if child.name == name { Some(child) } else { child.find(name) }
            },
        )
    }

    /// Every outermost element of this name.
    pub fn every<'b>(&'b self, name: &str, found: &mut Vec<&'b Element<'a>>) {
        for child in self.elements() {
            if child.name == name { found.push(child) } else { child.every(name, found) }
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        self.gather(&mut text);
        text
    }

    fn gather(&self, out: &mut String) {
        for node in &self.nodes {
            match node {
                Node::Text(text) => out.push_str(text),
                Node::Element(element) => element.gather(out),
            }
        }
    }
}

pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn element<'a>(tag: &BytesStart<'_>) -> Element<'a> {
    let name = tag.name();
    let mut attributes = tag.attributes();
    let attributes = attributes.with_checks(false).flatten().map(|attribute| {
        let key = attribute.key.as_ref().to_owned();
        let value: &str = attribute.value.as_ref();
        (key, quick_xml::escape::unescape(value).unwrap_or(Cow::Borrowed(value)).into_owned())
    });
    Element {
        name: Cow::Owned(local(name.as_ref()).to_owned()),
        attributes: attributes.collect(),
        nodes: Vec::new(),
    }
}

/// The part's root element. Broken XML gives what came before the break.
pub fn parse(source: &str) -> Option<Element<'_>> {
    let mut reader = Reader::from_str(source);
    reader.config_mut().check_end_names = false;
    let mut stack = vec![Element::default()];
    for _ in 0..NODES {
        let node = match reader.read_event() {
            Ok(Event::Start(tag)) if stack.len() <= DEPTH => {
                stack.push(element(&tag));
                continue;
            }
            // Too deep to follow; what is below is dropped.
            Ok(Event::Start(tag)) => {
                if reader.read_to_end(tag.name()).is_err() {
                    break;
                }
                continue;
            }
            Ok(Event::Empty(tag)) => Node::Element(element(&tag)),
            Ok(Event::End(_)) if stack.len() > 1 => match stack.pop() {
                Some(done) => Node::Element(done),
                None => break,
            },
            Ok(Event::Text(text)) => Node::Text(text.into_inner()),
            Ok(Event::CData(text)) => Node::Text(text.into_inner()),
            Ok(Event::GeneralRef(name)) => {
                let name = format!("&{};", &*name);
                let text = quick_xml::escape::unescape(&name).map(Cow::into_owned);
                Node::Text(text.unwrap_or_default().into())
            }
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => continue,
        };
        stack.last_mut()?.nodes.push(node);
    }
    while stack.len() > 1 {
        let done = stack.pop()?;
        stack.last_mut()?.nodes.push(Node::Element(done));
    }
    stack.pop()?.nodes.into_iter().find_map(|node| match node {
        Node::Element(element) => Some(element),
        Node::Text(_) => None,
    })
}
