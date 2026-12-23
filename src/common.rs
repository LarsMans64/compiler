#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Location {
    pub file: String,
    pub line: usize,
    pub column: usize,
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