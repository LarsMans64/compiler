use crate::ast::{AssignmentTarget, BinaryOp, Construct, Expression, Function, Program, Statement, TypeDef, UnaryOperator};
use crate::common::{Location, Pos};
use crate::lexer::{PositionedToken, Token};

pub type ParseError = String;

pub struct ParseState {
    tokens: Vec<PositionedToken>,
}

impl ParseState {
    pub fn new(tokens: Vec<PositionedToken>) -> Self {
        ParseState {
            tokens: tokens.into_iter().rev().collect(),
        }
    }

    fn peek(&self) -> &Token {
        &self.peek_pos().item
    }

    fn peek_pos(&self) -> &PositionedToken {
        if let Some(token) = self.tokens.last() {
            return token;
        }
        panic!("should not continue parsing after end of file has been encountered")
    }

    fn advance(&mut self) -> PositionedToken {
        if let Some(token) = self.tokens.pop() {
            return token;
        }
        panic!("should not continue parsing after end of file has been encountered")
    }

    fn expect(&mut self, token: Token) -> Result<PositionedToken, ParseError> {
        let got = self.advance();
        if token == got.item {
            return Ok(got);
        }
        Err(error_message(&token.show(), got))
    }
}

type ParseResult<T> = Result<Pos<T>, ParseError>;
type ParseListResult<T> = Result<Vec<Pos<T>>, ParseError>;

fn ok<T, X>(item: T, first_token: Pos<X>) -> ParseResult<T> {
    Ok(Pos::from(item, first_token))
}

fn error_message(expected: &str, got: PositionedToken) -> String {
    format!("Expected {} at {}:{}, got {}", expected, got.location.line, got.location.column, got.item.show())
}

fn error_message_tokens(tokens: Vec<Token>, got: PositionedToken) -> String {
    let mut expected: Vec<String> = tokens.iter().flat_map(|token| vec![token.show(), String::from(" or ")]).collect();
    expected.pop();
    error_message(&expected.iter().fold(String::new(), |b, x| b + x), got)
}

pub fn parse_program(state: &mut ParseState, path: &str) -> ParseResult<Program> {
    let mut program = Program::new();
    while state.peek() != &Token::EndOfFile {
        program.push(parse_construct(state)?);
    }
    Ok(Pos::new(program, Location {file: path.to_string(), line: 0, column: 0 }))
}

fn parse_construct(state: &mut ParseState) -> ParseResult<Construct> {
    match state.peek() {
        Token::Function => {
            let first_token = state.advance();
            let name = parse_identifier(state)?;
            let args = parse_args(state)?;
            let return_type = if state.peek() == &Token::Arrow {
                state.advance();
                Some(parse_type_def(state)?)
            } else {
                None
            };
            let body = parse_body(state)?;
            ok(Construct::Function(Function { name, args, return_type, body }), first_token)
        },
        Token::Type => {
            let first_token = state.advance();
            let name = parse_identifier(state)?;
            state.expect(Token::Is)?;
            let type_def = parse_type_def(state)?;
            state.expect(Token::End)?;
            ok(Construct::TypeAlias(name, type_def), first_token)
        },
        _ => Err(error_message_tokens(vec![Token::Function, Token::Type], state.advance()))
    }
}

fn parse_type_def(state: &mut ParseState) -> ParseResult<TypeDef> {
    let first_token = state.advance();
    let location = first_token.location.clone();
    ok(match &first_token.item {
        Token::BooleanType => TypeDef::Boolean,
        Token::IntegerType => TypeDef::Integer,
        Token::CharacterType => TypeDef::Character,
        Token::Amp => TypeDef::Pointer(Box::new(parse_type_def(state)?)),
        Token::BracketOpen => {
            let typ = parse_type_def(state)?;
            state.expect(Token::BracketClose)?;
            TypeDef::Array(Box::new(typ))
        }
        Token::Identifier(name) => TypeDef::Custom(Pos::new(name.clone(), location)),
        _ => return Err(error_message("a type", state.advance()))
    }, first_token)
}

fn parse_body(state: &mut ParseState) -> ParseListResult<Statement> {
    state.expect(Token::BraceOpen)?;
    let mut statements = Vec::new();
    loop {
        if let Token::BraceClose = state.peek() {
            state.advance();
            break;
        }
        statements.push(parse_statement(state)?);
    }
    Ok(statements)
}

fn parse_statement(state: &mut ParseState) -> ParseResult<Statement> {
    match state.peek() {
        Token::Var => {
            let first_token = state.advance();
            let name = parse_identifier(state)?;
            let type_hint = if state.peek() == &Token::Colon {
                state.advance();
                Some(parse_type_def(state)?)
            } else {
                None
            };
            state.expect(Token::Is)?;
            let expr = parse_expr(state)?;
            state.expect(Token::End)?;
            ok(Statement::Declaration { var_name: name, type_hint, expression: expr}, first_token)
        }
        Token::Return => {
            let first_token = state.advance();
            if let Token::End = state.peek() {
                state.advance();
                return ok(Statement::Return(None), first_token);
            }
            let expression = parse_expr(state)?;
            state.expect(Token::End)?;
            ok(Statement::Return(Some(expression)), first_token)
        }
        Token::If => parse_if(state),
        Token::While => {
            let first_token = state.advance();
            let condition = parse_expr(state)?;
            let then = parse_body(state)?;
            ok(Statement::While {condition, then}, first_token)
        }
        Token::Identifier(_) => {
            let target = parse_assignment_target(state)?;
            let location = target.location.clone();

            // Call
            if let AssignmentTarget::Variable(name) = &target.item {
                if state.peek() == &Token::ParOpen {
                    state.advance();
                    let args = parse_list(state, parse_expr, Token::ParClose)?;
                    state.expect(Token::End)?;
                    return ok(Statement::Call(Pos::new((name.clone(), args), location)), target);
                }
            }

            // Assign
            state.expect(Token::Is)?;
            let expression = parse_expr(state)?;
            state.expect(Token::End)?;
            Ok(Pos::new(Statement::Assignment {target, expression}, location))
        },
        _ => Err(error_message("a statement", state.advance())),
    }
}

fn parse_assignment_target(state: &mut ParseState) -> ParseResult<AssignmentTarget> {
    let mut target = parse_assignment_target_rest(state)?;
    let location = target.location.clone();
    loop {
        match state.peek() {
            Token::BracketOpen => {
                state.advance();
                target = Pos::new(AssignmentTarget::Index(Box::new(target), parse_expr(state)?), location.clone());
                state.expect(Token::BracketClose)?;
            }
            Token::Star => {
                state.advance();
                target = Pos::new(AssignmentTarget::Dereference(Box::new(target)), location.clone());
            }
            _ => break,
        }
    }
    Ok(target)
}

fn parse_assignment_target_rest(state: &mut ParseState) -> ParseResult<AssignmentTarget> {
    match state.peek() {
        Token::Identifier(name) => {
            let new_name = name.clone();
            let first_token = state.advance();
            ok(AssignmentTarget::Variable(Pos::new(new_name, first_token.location.clone())), first_token)
        }
        _ => Err(error_message("an assignment target", state.advance()))
    }
}

fn parse_if(state: &mut ParseState) -> ParseResult<Statement> {
    let first_token = state.expect(Token::If)?;
    let condition = parse_expr(state)?;
    let then = parse_body(state)?;
    let otherwise = parse_else(state)?;
    ok(Statement::If {condition, then, otherwise}, first_token)
}

fn parse_else(state: &mut ParseState) -> ParseListResult<Statement> {
    if state.peek() != &Token::Else {
        return Ok(Vec::new());
    }
    state.advance();
    if let Token::If = state.peek() {
        return Ok(vec![parse_if(state)?]);
    }
    Ok(parse_body(state)?)
}

fn parse_args(state: &mut ParseState) -> ParseListResult<(Pos<String>, Pos<TypeDef>)> {
    state.expect(Token::ParOpen)?;
    let args = parse_list(state, parse_arg, Token::ParClose)?;
    Ok(args)
}

fn parse_arg(state: &mut ParseState) -> ParseResult<(Pos<String>, Pos<TypeDef>)> {
    let name = parse_identifier(state)?;
    state.expect(Token::Colon)?;
    let typ = parse_type_def(state)?;
    ok((name.clone(), typ), name)
}

fn parse_identifier(state: &mut ParseState) -> ParseResult<String> {
    let got = state.advance();
    if let Token::Identifier(name) = &got.item {
        return ok(name.clone(), got);
    }
    Err(error_message("identifier", got))
}

fn parse_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_and_expr, &[Token::Bar])
}

fn parse_and_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_equality_expr, &[Token::Amp])
}

fn parse_equality_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_relation_expr, &[Token::Eq, Token::Neq])
}

fn parse_relation_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_additive_expr, &[Token::Lt, Token::Gt, Token::Lte, Token::Gte])
}

fn parse_additive_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_multiplicative_expr, &[Token::Plus, Token::Minus])
}

fn parse_multiplicative_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_exponential_expr, &[Token::Star, Token::Slash])
}

fn parse_exponential_expr(state: &mut ParseState) -> ParseResult<Expression> {
    parse_binary_expr(state, parse_access_expr, &[Token::Caret])
}

fn parse_access_expr(state: &mut ParseState) -> ParseResult<Expression> {
    let mut expr = parse_unary_expr(state)?;
    let location = expr.location.clone();
    loop {
        let next_token = state.peek().clone();
        if next_token != Token::BracketOpen {
            break;
        }
        state.advance();
        expr = Pos::new(Expression::Access(Box::new(expr), Box::new(parse_unary_expr(state)?)), location.clone());
        state.expect(Token::BracketClose)?;
    }
    Ok(expr)
}

fn parse_unary_expr(state: &mut ParseState) -> ParseResult<Expression> {
    match state.peek() {
        Token::Minus => unary(state, UnaryOperator::Minus),
        Token::Excl => unary(state, UnaryOperator::Not),
        Token::Star => unary(state, UnaryOperator::Dereference),
        _ => parse_unit_expr(state),
    }
}

fn unary(state: &mut ParseState, operator: UnaryOperator) -> ParseResult<Expression> {
    let token = state.advance();
    ok(Expression::UnaryOperation(Pos::from(operator, token.clone()), Box::new(parse_unit_expr(state)?)), token)
}

fn parse_unit_expr(state: &mut ParseState) -> ParseResult<Expression> {
    let next = state.advance();
    Ok(Pos::new(match next.item {
        Token::ParOpen => {
            let inner = parse_expr(state)?;
            state.expect(Token::ParClose)?;
            inner.item
        }
        Token::BracketOpen => Expression::Array(parse_list(state, parse_expr, Token::BracketClose)?),
        Token::Amp => Expression::AddressOf(parse_identifier(state)?),
        Token::Boolean(value) => Expression::Boolean(value),
        Token::Integer(value) => Expression::Integer(value),
        Token::Character(value) => Expression::Character(value),
        Token::String(value) => Expression::String(value),
        Token::Identifier(name) => {
            let name = name.clone();
            if let Token::ParOpen = state.peek() {
                state.advance();
                let args = parse_list(state, parse_expr, Token::ParClose)?;
                Expression::Call(Pos::new((Pos::new(name, next.location.clone()), args), next.location.clone()))
            } else {
                Expression::Variable(name)
            }
        }
        _ => return Err(error_message("expression", state.advance())),
    }, next.location))
}

fn parse_list<T, F>(state: &mut ParseState, inner: F, terminator: Token) -> ParseListResult<T>
    where F: Fn(&mut ParseState) -> ParseResult<T>
{
    let mut items = Vec::new();
    if state.peek() != &terminator {
        items.push(inner(state)?);
        while let Token::Comma = state.peek() {
            state.advance();
            if state.peek() == &terminator {
                break;   // trailing comma
            }
            items.push(inner(state)?);
        }
    }
    state.expect(terminator)?;
    Ok(items)
}

fn parse_binary_expr<F>(state: &mut ParseState, inner: F, ops: &[Token]) -> ParseResult<Expression>
    where F: Fn(&mut ParseState) -> ParseResult<Expression>
{
    let mut expr = inner(state)?;
    let location = expr.location.clone();
    loop {
        if !ops.contains(&state.peek()) {
            break;
        }
        let op = state.advance();
        expr = Pos::new(Expression::BinaryOperation(Box::new(expr), Pos::from(token_to_binary_op(&op.item).clone(), op), Box::new(inner(state)?)), location.clone());
    }
    Ok(expr)
}

fn token_to_binary_op(token: &Token) -> BinaryOp {
    match token {
        Token::Eq => BinaryOp::Eq,
        Token::Neq => BinaryOp::Neq,
        Token::Gt => BinaryOp::Gt,
        Token::Lt => BinaryOp::Lt,
        Token::Gte => BinaryOp::Gte,
        Token::Lte => BinaryOp::Lte,
        Token::Amp => BinaryOp::And,
        Token::Bar => BinaryOp::Or,
        Token::Caret => BinaryOp::Xor,
        Token::Plus => BinaryOp::Plus,
        Token::Star => BinaryOp::Times,
        Token::Minus => BinaryOp::Minus,
        Token::Slash => BinaryOp::DividedBy,
        _ => panic!("unexpected token {:?}", token)
    }
}

// #[cfg(test)]
// mod tests {
//     use super::*;
//     use crate::lexer;
//
//     #[test]
//     fn test_expr_order() {
//         let code = lexer::process("2 == 1 + 1 * 1").unwrap();
//         let expected = Expression::BinaryOperation(
//             Box::new(Expression::Integer(2)),
//             BinaryOp::Eq,
//             Box::new(Expression::BinaryOperation(
//                 Box::new(Expression::Integer(1)),
//                 BinaryOp::Plus,
//                 Box::new(Expression::BinaryOperation (
//                     Box::new(Expression::Integer(1)),
//                     BinaryOp::Times,
//                     Box::new(Expression::Integer(1)),
//                 )),
//             )),
//         );
//
//         assert_eq!(parse_expr(&mut ParseState::new(code)).unwrap(), expected)
//     }
//
//     #[test]
//     fn test_expr_left_recursion() {
//         let code = lexer::process("1 & 2 & 3").unwrap();
//         let expected = Expression::BinaryOperation(
//             Box::new(Expression::BinaryOperation (
//                 Box::new(Expression::Integer(1)),
//                 BinaryOp::And,
//                 Box::new(Expression::Integer(2)),
//             )),
//             BinaryOp::And,
//             Box::new(Expression::Integer(3)),
//         );
//
//         assert_eq!(parse_expr(&mut ParseState::new(code)).unwrap(), expected)
//     }
// }
