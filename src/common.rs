use std::fmt::{Display, Formatter};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Location {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

impl Display for Location {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Pos<T> {
    pub item: T,
    pub location: Location,
}

impl<T> Pos<T> {
    pub fn new(item: T, location: Location) -> Self {
        Pos { item, location }
    }

    pub fn from<X>(item: T, other: Pos<X>) -> Pos<T> {
        Pos {
            item,
            location: other.location,
        }
    }
}

pub fn intersperse<T: Clone>(vec: Vec<T>, separator: T) -> Vec<T> {
    vec.into_iter().enumerate().flat_map(|(i, x)| {
        if i == 0 {
            return vec![x];
        }
        vec![separator.clone(), x]
    }).collect()
}