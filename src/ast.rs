use crate::common::Pos;
use std::fmt::{Display, Formatter};

pub type Program = Vec<Pos<Construct>>;

pub enum Construct {
    Function(Function),
    TypeAlias(Pos<String>, Pos<TypeDef>),
}

#[derive(Debug)]
pub struct Function {
    pub name: Pos<String>,
    pub args: Vec<Pos<Argument>>,
    pub return_type: Option<Pos<TypeDef>>,
    pub body: Vec<Pos<Statement>>,
}

#[derive(Debug, Clone)]
pub enum TypeDef {
    Integer,
    Boolean,
    Character,
    Pointer(Box<Pos<TypeDef>>),
    Array(Box<Pos<TypeDef>>),
    Custom(Pos<String>),
}

pub type Argument = (Pos<String>, Pos<TypeDef>);

#[derive(Debug)]
pub enum Statement {
    Declaration { var_name: Pos<String>, type_hint: Option<Pos<TypeDef>>, expression: Pos<Expression> },
    Assignment { target: Pos<AssignmentTarget>, expression: Pos<Expression> },
    Call(Pos<Call>),
    Return(Option<Pos<Expression>>),
    If { condition: Pos<Expression>, then: Vec<Pos<Statement>>, otherwise: Vec<Pos<Statement>> },
    While { condition: Pos<Expression>, then: Vec<Pos<Statement>> },
}

#[derive(Debug)]
pub enum AssignmentTarget {
    Index(Box<Pos<AssignmentTarget>>, Pos<Expression>),
    Dereference(Box<Pos<AssignmentTarget>>),
    Variable(Pos<String>),
}

pub type Call = (Pos<String>, Vec<Pos<Expression>>);

#[derive(Debug, PartialEq)]
pub enum Expression {
    BinaryOperation(Box<Pos<Expression>>, Pos<BinaryOp>, Box<Pos<Expression>>),
    UnaryOperation(Pos<UnaryOperator>, Box<Pos<Expression>>),
    Call(Pos<Call>),
    Array(Vec<Pos<Expression>>),
    Access(Box<Pos<Expression>>, Box<Pos<Expression>>),
    AddressOf(Pos<String>),
    Integer(u32),
    Boolean(bool),
    Character(char),
    String(String),
    Variable(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum BinaryOp {
    Plus,
    Minus,
    Times,
    DividedBy,
    And,
    Or,
    Xor,
    Eq,
    Neq,
    Lt,
    Gt,
    Lte,
    Gte,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnaryOperator {
    Minus,
    Not,
    Dereference,
}

impl Display for BinaryOp {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", match self {
            BinaryOp::Plus => "+",
            BinaryOp::Minus => "-",
            BinaryOp::Times => "*",
            BinaryOp::DividedBy => "/",
            BinaryOp::And => "&",
            BinaryOp::Or => "|",
            BinaryOp::Xor => "^",
            BinaryOp::Eq => "==",
            BinaryOp::Neq => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Gt => ">",
            BinaryOp::Lte => "<=",
            BinaryOp::Gte => ">=",
        }.to_string())
    }
}

impl Display for UnaryOperator {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", match self {
            UnaryOperator::Minus => "-",
            UnaryOperator::Not => "!",
            UnaryOperator::Dereference => "*",
        }.to_string())
    }
}

impl Display for TypeDef {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", match self {
            TypeDef::Integer => "int".to_string(),
            TypeDef::Boolean => "bool".to_string(),
            TypeDef::Character => "char".to_string(),
            TypeDef::Pointer(t) => format!("{}*", t.item),
            TypeDef::Array(t) => format!("[{}]", t.item),
            TypeDef::Custom(name) => name.item.clone(),
        })
    }
}