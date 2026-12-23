use crate::ast::{AssignmentTarget, BinaryOp, Call, Construct, Expression, Function, Program, Statement, TypeDef, UnaryOperator};
use crate::common::{Location, Pos};
use crate::ir_tree::{Action, Body, Computation, DataSize, FunctionContext, LocalOffset, ProgramResult, SizedComp};
use std::cmp::PartialEq;
use std::collections::HashMap;

#[derive(PartialEq, Clone)]
struct FunctionSignature {
    name: String,
    args: Vec<Type>,
    return_type: Option<Type>,
}

type Scope = HashMap<String, (VarDef, LocalOffset)>;

#[derive(Debug, PartialEq, Clone)]
struct VarDef {
    name: String,
    typ: Type,
    is_arg: bool,
}

type CheckerResult<T> = Result<T, CheckerError>;

type CheckerError = String;

fn checker_error<T>(error: String, at: &Location) -> CheckerResult<T> {
    Err(checker_error_message(error, at))
}

fn checker_error_message(error: String, at: &Location) -> String {
    format!("Compilation error at {}:{}: {}", at.line, at.column, error)
}

type TypeMap = HashMap<String, Type>;
type TypeTempMap = HashMap<String, Option<Type>>;
type FunctionMap = HashMap<String, FunctionSignature>;
type FunctionTempMap = HashMap<String, Option<FunctionSignature>>;

pub struct Checker {
    functions: FunctionMap,
    types: TypeMap,
    stack: Vec<Scope>,
    var_offset: LocalOffset,
    arg_offset: LocalOffset,
}

impl Checker {
    fn push_scope(&mut self) {
        self.stack.push(Scope::new());
    }

    fn pop_scope(&mut self) {
        self.stack.pop();
    }

    fn define_var(&mut self, var: VarDef) -> LocalOffset {
        let scope = self.stack.last_mut().unwrap();
        let offset = if var.is_arg {
            let old = self.arg_offset;
            self.arg_offset += var.typ.size() as LocalOffset;
            old
        } else {
            let old = self.var_offset;
            self.var_offset += var.typ.size() as LocalOffset;
            old
        };
        if scope.insert(var.name.clone(), (var, offset)) != None {
            panic!("Defined a variable without checking its existence")
        }
        offset
    }

    fn query_var(&self, name: &str, location: &Location) -> CheckerResult<&(VarDef, LocalOffset)> {
        let Some(scope) = self.stack.iter().rev().find(|scope| scope.get(name).is_some()) else {
            return checker_error(format!("Variable \"{}\" does not exist", name), location)
        };
        Ok(scope.get(name).unwrap())
    }

    fn get_type(&self, def: &TypeDef) -> CheckerResult<Type> {
        Type::from_def(def, &self.types)
    }

    pub fn check_program(program: &Program) -> CheckerResult<ProgramResult> {
        let mut temp_funs = FunctionTempMap::new();
        let mut temp_types = TypeTempMap::new();

        // Discovery
        for construct in program {
            match &construct.item {
                Construct::Function (Function { name, .. }) => {
                    if temp_funs.contains_key(&name.item) {
                        return checker_error(format!("Duplicate definition of function {}", name.item), &name.location);
                    }
                    temp_funs.insert(name.item.clone(), None);
                }
                Construct::TypeAlias(name, ..) => {
                    if temp_types.contains_key(&name.item) {
                        return checker_error(format!("Duplicate definition of type alias {}", name.item), &name.location);
                    }
                    temp_types.insert(name.item.clone(), None);
                }
            }
        }

        // Resolution
        loop {
            let mut changed = false;

            for construct in program {
                match &construct.item {
                    Construct::Function(Function { name, args, return_type, .. }) => {
                        if temp_funs[&name.item].is_some() { continue }

                        let found_return_type = return_type.clone().map(|t| Type::from_def_temp(&t.item, &temp_types));
                        if found_return_type.clone().map_or(false, |ret| ret.is_none()) { continue }

                        let found_args: Vec<Option<Type>> = args.iter().map(|arg| Type::from_def_temp(&arg.item.1.item, &temp_types)).collect();
                        if found_args.iter().any(|arg| arg.is_none()) { continue }

                        temp_funs.insert(
                            name.item.clone(),
                            Some(FunctionSignature {
                                name: name.item.clone(),
                                args: found_args.iter().map(|x| x.clone().unwrap()).collect(),
                                return_type: found_return_type.map(Option::unwrap),
                            })
                        );
                        changed = true
                    }
                    Construct::TypeAlias(name, type_def) => {
                        if temp_types[&name.item].is_some() { continue }

                        let found_type = Type::from_def_temp(&type_def.item, &temp_types);
                        if found_type.is_none() { continue }

                        temp_types.insert(name.item.clone(), Some(found_type.unwrap()));
                        changed = true
                    }
                }
            }

            if !changed {
                break;
            }
        }

        let mut funs = library_functions();
        let mut types = TypeMap::new();

        let mut errors: Vec<CheckerError> = Vec::new();

        // Preparation
        for construct in program {
            match &construct.item {
                Construct::Function(Function { name, .. }) => {
                    match &temp_funs[&name.item] {
                        Some(fun) => {
                            funs.insert(name.item.clone(), fun.clone());
                        }
                        None => {
                            errors.push(checker_error_message(
                                format!("Unable to resolve signature types of function \"{}\" because one of the types contains a loop", name.item),
                                &name.location));
                        }
                    }
                }
                Construct::TypeAlias(name, type_def) => {
                    match &temp_types[&name.item] {
                        Some(typ) => {
                            types.insert(name.item.clone(), typ.clone());
                        }
                        None => {
                            errors.push(checker_error_message(
                                format!("Unable to resolve type of type alias \"{}\" because \"{}\" contains a loop", name.item, type_def.item.show()),
                                &name.location))
                        }
                    }
                }
            }
        }

        if let Some(error) = collect_errors(&mut errors) {
            return Err(error);
        }

        let mut checker = Checker {
            functions: funs,
            types,
            stack: Vec::new(),
            var_offset: 0,
            arg_offset: 0,
        };

        let mut result = ProgramResult::new();
        for construct in program {
            if let Construct::Function(f) = &construct.item {
                match checker.check_function(&f) {
                    Ok(p) => {result.insert(f.name.item.clone(), p);}
                    Err(e) => {errors.push(e);}
                }
            }
        }

        if let Some(error) = collect_errors(&mut errors) {
            return Err(error);
        }

        Ok(result)
    }

    fn check_function(&mut self, fun: &Function) -> CheckerResult<(FunctionContext, Body)> {
        self.push_scope();

        for arg in &fun.args {
            self.define_var(VarDef {
                name: arg.item.0.item.clone(),
                typ: self.get_type(&arg.item.1.item)?,
                is_arg: true,
            });
        }

        let (body, returns) = self.check_body(&fun.body, fun)?;

        if !returns && fun.return_type.is_some() {
            return checker_error(format!("Function \"{}\" is not guaranteed to return", fun.name.item), &fun.name.location)
        }

        self.pop_scope();

        let return_size = match &fun.return_type {
            Some(typ) => self.get_type(&typ.item)?.size(),
            None => 0,
        };

        let function_context = FunctionContext {
            args_size: self.arg_offset,
            vars_size: self.var_offset,
            return_size,
        };

        Ok((function_context, body))
    }

    fn check_body(&mut self, statements: &Vec<Pos<Statement>>, function: &Function) -> CheckerResult<(Body, bool)> {
        let mut body = Vec::new();
        let mut returns = false;

        for statement in statements {
            let (action, fun_returns) = self.check_statement(&statement, &function)?;
            body.push(action);
            returns |= fun_returns;
        }

        Ok((body, returns))
    }

    fn check_statement(&mut self, stmt: &Pos<Statement>, function: &Function) -> CheckerResult<(Action, bool)> {
        Ok(match &stmt.item {
            Statement::Declaration { var_name, type_hint, expression } => {
                if let Ok(_) = self.query_var(&var_name.item, &var_name.location) {
                    return checker_error(format!("Variable \"{}\" is already declared", var_name.item), &var_name.location)
                }

                let (found_type, comp) = self.check_expression(expression)?;

                if let Some(expected) = type_hint {
                    let expected = self.get_type(&expected.item)?;
                    if found_type != expected {
                        return checker_error(format!("Conflicting types: expected \"{}\" but found \"{}\"", expected.show(), found_type.show()), &expression.location);
                    }
                }

                let var = VarDef {
                    name: var_name.item.clone(),
                    typ: found_type,
                    is_arg: false
                };

                let offset = self.define_var(var);

                (Action::StoreVar(offset, Vec::new(), comp), false)
            }
            Statement::Assignment { target, expression } => {
                let (target_type, var, indices) = self.check_assignment_target(target)?;
                let (found_type, comp) = self.check_expression(expression)?;
                if target_type != found_type {
                    return checker_error(format!("Cannot assign variable of type \"{}\" to \"{}\"", target_type.show(), found_type.show()), &expression.location);
                }
                if var.0.is_arg {
                    (Action::StoreArg(var.1, indices, comp), false)
                } else {
                    (Action::StoreVar(var.1, indices, comp), false)
                }
            }
            Statement::Call(call) => {
                let (typ, comps) = self.check_call(call)?;
                let return_size = typ.map_or_default(|t| t.size());
                (Action::Call(call.item.0.item.clone(), comps, return_size), false)
            }
            Statement::Return(expression) => {
                let found_type = match expression {
                    Some(e) => Some(self.check_expression(e)?),
                    None => None
                };
                let location = match expression {
                    Some(e) => &e.location,
                    None => &stmt.location,
                };

                if let Some(expected) = &function.return_type {
                    let expected = self.get_type(&expected.item)?;
                    let Some((found, comp)) = found_type else {
                        return checker_error(format!("Invalid return type: expression expected of type \"{}\"", expected.show()), location);
                    };
                    if found != expected {
                        return checker_error(format!("Invalid return type: function \"{}\" requires \"{}\" but found \"{}\"", function.name.item, expected.show(), found.show()), location);
                    }
                    (Action::Return(Some(comp)), true)
                } else {
                    if let Some((found, _)) = found_type {
                        return checker_error(format!("Invalid return type: function \"{}\" has no return type, but found \"{}\"", function.name.item, found.show()), location);
                    };
                    (Action::Return(None), true)
                }
            }
            Statement::If { condition, then, otherwise } => {
                let (condition_type, comp) = self.check_expression(condition)?;
                if condition_type != Type::Boolean {
                    return checker_error(format!("Expected boolean condition, found \"{}\"", condition_type.show()), &condition.location);
                }

                self.push_scope();
                let (then_body, then_returns) = self.check_body(then, function)?;
                self.pop_scope();

                self.push_scope();
                let (otherwise_body, otherwise_returns) = self.check_body(otherwise, function)?;
                self.pop_scope();

                (Action::If(comp, then_body, otherwise_body), then_returns && otherwise_returns)
            }
            Statement::While { condition, then } => {
                let (condition_type, comp) = self.check_expression(condition)?;
                if condition_type != Type::Boolean {
                    return checker_error(format!("Expected boolean condition, found \"{}\"", condition_type.show()), &condition.location);
                }

                self.push_scope();
                let (then_body, then_returns) = self.check_body(then, function)?;
                self.pop_scope();

                (Action::While(comp, then_body), then_returns)
            }
        })
    }

    fn check_assignment_target(&mut self, target: &Pos<AssignmentTarget>) -> CheckerResult<(Type, (VarDef, LocalOffset), Vec<SizedComp>)> {
        match &target.item {
            AssignmentTarget::Index(target, index) => {
                let (target_type, var, mut indices) = self.check_assignment_target(target)?;
                let (index_type, comp) = self.check_expression(index)?;
                if index_type != Type::Integer {
                    return checker_error(format!("Type \"{}\" cannot be indexed by \"{}\"", target_type.show(), index_type.show()), &index.location)
                }
                if let Type::Array(inner) = target_type {
                    indices.push(comp);
                    return Ok((*inner, var, indices));
                }
                checker_error(format!("Type \"{}\" cannot be indexed", target_type.show()), &target.location)
            }
            AssignmentTarget::Dereference(target) => {
                let (target_type, var, mut indices) = self.check_assignment_target(target)?;
                if let Type::Pointer(inner) = target_type {
                    indices.push(sized(Computation::Constant(0), Type::Integer.size()));
                    return Ok((*inner, var, indices));
                }
                checker_error(format!("Type \"{}\" cannot be indexed", target_type.show()), &target.location)
            }
            AssignmentTarget::Variable(name) => {
                let var = self.query_var(&name.item, &name.location)?;
                Ok((var.0.typ.clone(), var.clone(), Vec::new()))
            }
        }
    }

    fn check_expression(&self, expr: &Pos<Expression>) -> CheckerResult<(Type, SizedComp)> {
        match &expr.item {
            Expression::BinaryOperation(e1, op, e2) => {
                let (type1, comp1) = self.check_expression(e1)?;
                let (type2, comp2) = self.check_expression(e2)?;
                let comp = Computation::Calculation(op.item.clone(), comp1, comp2);
                match op.item {
                    BinaryOp::Plus | BinaryOp::Minus | BinaryOp::Times | BinaryOp::DividedBy => {
                        if type1 == Type::Integer && type2 == Type::Integer {
                            return Ok((Type::Integer, sized(comp, Type::Integer.size())));
                        }
                    }
                    BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => {
                        if type1 == Type::Integer && type2 == Type::Integer {
                            return Ok((Type::Integer, sized(comp, Type::Integer.size())));
                        }
                        if type1 == Type::Boolean && type2 == Type::Boolean {
                            return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                        }
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                    }
                    BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Lte | BinaryOp::Gte => {
                        if type1 == Type::Integer && type2 == Type::Integer {
                            return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                        }
                    }
                };
                checker_error(format!("Cannot perform {} to \"{}\" and \"{}\"", op.item.show(), type1.show(), type2.show()), &expr.location)
            }
            Expression::UnaryOperation(op, inner_expr) => {
                let (typ, comp) = self.check_expression(inner_expr)?;
                match op.item {
                    UnaryOperator::Minus => {
                        if typ == Type::Integer {
                            return Ok((Type::Integer, sized(Computation::Calculation(
                                BinaryOp::Minus,
                                sized(Computation::Zero, Type::Integer.size()),
                                comp
                            ), Type::Integer.size())));
                        }
                    }
                    UnaryOperator::Not => {
                        if typ == Type::Boolean {
                            return Ok((Type::Boolean, sized(Computation::Calculation(
                                BinaryOp::Xor,
                                sized(Computation::Constant(1), Type::Boolean.size()),
                                comp
                            ), Type::Boolean.size())));
                        }
                    }
                    UnaryOperator::Dereference => {
                        if let Type::Pointer(inner) = typ {
                            let inner_size = inner.size();
                            return Ok((*inner, sized(Computation::Dereference(comp), inner_size)));
                        }
                    }
                }
                checker_error(format!("Cannot perform {} to \"{}\"", op.item.show(), typ.show()), &expr.location)
            }
            Expression::Array(values) => {
                let first_expr = values.first().unwrap();
                let (first_type, first_comp) = self.check_expression(first_expr)?;
                let mut contexts = vec![first_comp];
                for value in values.iter().skip(1) {
                    let (other_type, comp) = self.check_expression(value)?;
                    if other_type != first_type {
                        return checker_error(format!(
                            "Array can't have more than one type: first type is \"{}\" but also found \"{}\"",
                            first_type.show(),
                            other_type.show(),
                        ), &value.location);
                    }
                    contexts.push(comp)
                }
                let array_type = Type::Array(Box::new(first_type));
                let array_context = sized(Computation::Array(contexts), array_type.size());
                Ok((array_type, array_context))
            }
            Expression::Access(expr, index) => {
                let (expr_type, comp1) = self.check_expression(expr)?;
                let (index_type, comp2) = self.check_expression(index)?;

                let Type::Integer = &index_type else {
                    return checker_error(format!("Type \"{}\" cannot be indexed by \"{}\"", expr_type.show(), index_type.show()), &index.location);
                };

                let Type::Array(inner) = expr_type else {
                    return checker_error(format!("Type \"{}\" cannot be indexed", expr_type.show()), &expr.location);
                };

                let inner_size = inner.size();
                Ok((*inner, sized(Computation::Access(comp1, comp2), inner_size)))
            }
            Expression::Call(call) => {
                if let (Some(typ), comps) = self.check_call(call)? {
                    let size = typ.size();
                    return Ok((typ, sized(Computation::Call(call.item.0.item.clone(), comps), size)))
                }
                checker_error(format!("Function used in expression, but \"{}\" does not return anything", call.item.0.item), &expr.location)
            }
            Expression::AddressOf(name) => {
                let (var, offset) = self.query_var(&name.item, &name.location)?;
                let typ = Type::Pointer(Box::new(var.typ.clone()));
                let comp = if var.is_arg {
                    Computation::AddressOfArg(*offset)
                } else {
                    Computation::AddressOfVar(*offset)
                };
                let size = typ.size();
                Ok((typ, sized(comp, size)))
            }
            Expression::Variable(name) => {
                let (var, offset) = self.query_var(name, &expr.location)?;
                let typ = var.typ.clone();
                let comp = if var.is_arg {
                    Computation::LocalVar(*offset)
                } else {
                    Computation::LocalArg(*offset)
                };
                let size = typ.size();
                Ok((typ, sized(comp, size)))
            }
            Expression::Integer(value) => Ok((Type::Integer, sized(Computation::Constant(*value), Type::Integer.size()))),
            Expression::Boolean(value) => Ok((Type::Boolean, sized(Computation::Constant(if *value { 1 } else { 0 }), Type::Boolean.size()))),
            Expression::Character(value) => Ok((Type::Character, sized(Computation::Constant(*value as u8 as u32), Type::Character.size()))),
            Expression::String(value) => {
                let characters = value.chars().map(|char| {
                    sized(Computation::Constant(char as u32), Type::Character.size())
                }).collect();
                let typ = Type::Array(Box::new(Type::Character));
                let size = typ.size();
                Ok((typ, sized(Computation::Array(characters), size)))
            }
        }
    }

    fn check_call(&self, call: &Pos<Call>) -> CheckerResult<(Option<Type>, Vec<SizedComp>)> {
        let (name, args) = &call.item;

        let Some(signature) = self.functions.get(&name.item) else {
            return checker_error(format!("Function \"{}\" does not exist", name.item), &call.location)
        };

        if signature.args.len() != args.len() {
            return checker_error(format!("Function \"{}\" requires {} arguments but found {}", name.item, signature.args.len(), args.len()), &call.location);
        }

        let mut comps = Vec::new();
        for i in 0..args.len() {
            let expr = &args[i];
            let expected_type = &signature.args[i];
            let (found_type, comp) = self.check_expression(expr)?;
            if expected_type != &found_type {
                return checker_error(format!("Invalid argument type: expected \"{}\" but found \"{}\"", expected_type.show(), found_type.show()), &expr.location);
            }
            comps.push(comp);
        }

        Ok((signature.return_type.clone(), comps))
    }
}

fn collect_errors(errors: &mut Vec<CheckerError>) -> Option<CheckerError> {
    if !errors.is_empty() {
        let mut all = String::new();
        for error in errors {
            all.push_str(&format!("{}\n", error));
        }
        return Some(all)
    }
    None
}

fn sized(c: Computation, size: DataSize) -> SizedComp {
    (Box::new(c), size)
}

fn library_functions() -> FunctionMap {
    let builtins = [
        FunctionSignature {name: "print".to_string(), args: vec![Type::Array(Box::new(Type::Character))], return_type: None},
        FunctionSignature {name: "println".to_string(), args: vec![Type::Array(Box::new(Type::Character))], return_type: None},
        FunctionSignature {name: "heap".to_string(), args: vec![Type::Integer], return_type: Some(Type::Pointer(Box::new(Type::Integer)))},
    ];
    builtins.into_iter().map(|s| (s.name.clone(), s)).collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Type {
    Integer,
    Boolean,
    Character,
    Pointer(Box<Type>),
    Array(Box<Type>),
}

impl Type {
    pub fn show(&self) -> String {
        match self {
            Type::Integer => String::from("int"),
            Type::Boolean => String::from("bool"),
            Type::Character => String::from("char"),
            Type::Pointer(t) => format!("&{}", t.show()),
            Type::Array(t) => format!("[{}]", t.show()),
        }
    }

    pub fn size(&self) -> DataSize {
        match self {
            Type::Integer => 1,
            Type::Boolean => 1,
            Type::Character => 1,
            Type::Pointer(_) => 1,
            Type::Array(_) => 1,
        }
    }

    fn from_def(def: &TypeDef, map: &TypeMap) -> CheckerResult<Type> {
        Ok(match def {
            TypeDef::Integer => Type::Integer,
            TypeDef::Boolean => Type::Boolean,
            TypeDef::Character => Type::Character,
            TypeDef::Pointer(inner) => Type::Pointer(Box::new(Self::from_def(&inner.item, map)?)),
            TypeDef::Array(inner) => Type::Array(Box::new(Self::from_def(&inner.item, map)?)),
            TypeDef::Custom(name) => {
                match map.get(&name.item) {
                    Some(typ) => typ.clone(),
                    None => return checker_error(format!("Type \"{}\" does not exist", name.item), &name.location),
                }
            },
        })
    }

    fn from_def_temp(def: &TypeDef, map: &TypeTempMap) -> Option<Type> {
        Some(match def {
            TypeDef::Integer => Type::Integer,
            TypeDef::Boolean => Type::Boolean,
            TypeDef::Character => Type::Character,
            TypeDef::Pointer(inner) => Type::Pointer(Box::new(Self::from_def_temp(&inner.item, map)?)),
            TypeDef::Array(inner) => Type::Array(Box::new(Self::from_def_temp(&inner.item, map)?)),
            TypeDef::Custom(name) => map.get(&name.item)?.clone()?,
        })
    }
}
