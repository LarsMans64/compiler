use crate::ast::{AssignmentTarget, BinaryOp, Call, Construct, Expression, Function, Program, Statement, TypeDef, UnaryOperator};
use crate::common::{Location, Pos};
use crate::ir_tree::{Action, Body, Computation, DataSize, FunctionContext, LocalOffset, ProgramResult, SizedComp};
use std::cell::RefCell;
use std::cmp::PartialEq;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::rc::Rc;

#[derive(PartialEq, Clone)]
struct FunctionSignature {
    name: String,
    args: Vec<Type>,
    return_type: Option<Type>,
}

type Scope = HashMap<String, (Rc<RefCell<VarDef>>, LocalOffset)>;

#[derive(Debug, PartialEq, Clone)]
struct VarDef {
    name: String,
    typ: Type,
    location: Location,
    is_arg: bool,
}

type CheckerResult<T> = Result<T, CheckerError>;

type CheckerError = String;

fn checker_error<T>(error: String, at: &Location) -> CheckerResult<T> {
    Err(checker_error_message(error, at))
}

fn checker_error_message(error: String, at: &Location) -> String {
    format!("Compilation error at {}: {}", at, error)
}

type TypeMap = HashMap<String, Type>;
type TypeTempMap = HashMap<String, Option<Type>>;
type FunctionMap = HashMap<String, FunctionSignature>;
type FunctionTempMap = HashMap<String, Option<FunctionSignature>>;

pub struct Checker {
    functions: FunctionMap,
    types: TypeMap,
    scope_stack: Vec<Scope>,
    var_offset: LocalOffset,
    arg_offset: LocalOffset,
}

impl Checker {
    fn push_scope(&mut self) {
        self.scope_stack.push(Scope::new());
    }

    fn pop_scope(&mut self) {
        self.scope_stack.pop();
    }

    fn define_var(&mut self, var: Rc<RefCell<VarDef>>) -> LocalOffset {
        let scope = self.scope_stack.last_mut().unwrap();
        let offset = if var.borrow().is_arg {
            let old = self.arg_offset;
            self.arg_offset += var.borrow().typ.size() as LocalOffset;
            old
        } else {
            let old = self.var_offset;
            self.var_offset += var.borrow().typ.size() as LocalOffset;
            old
        };
        if scope.insert(var.borrow().name.clone(), (var.clone(), offset)) != None {
            panic!("Defined a variable without checking its existence")
        }
        offset
    }

    fn query_var(&self, name: &str, location: &Location) -> CheckerResult<&(Rc<RefCell<VarDef>>, LocalOffset)> {
        let Some(scope) = self.scope_stack.iter().rev().find(|scope| scope.get(name).is_some()) else {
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
                        if let Some(ret) = &found_return_type {
                            match ret {
                                Ok(t) => if t.is_none() { continue },
                                Err(e) => return Err(e.clone()),
                            }
                        }

                        let found_args = args.iter().map(|arg| Type::from_def_temp(&arg.item.1.item, &temp_types)).collect::<Vec<_>>();
                        for arg in &found_args {
                            match arg {
                                Ok(t) => if t.is_none() { continue },
                                Err(e) => return Err(e.clone()),
                            }
                        }

                        temp_funs.insert(
                            name.item.clone(),
                            Some(FunctionSignature {
                                name: name.item.clone(),
                                args: found_args.into_iter().map(CheckerResult::unwrap).map(Option::unwrap).collect(),
                                return_type: found_return_type.map(CheckerResult::unwrap).map(Option::unwrap),
                            })
                        );
                        changed = true
                    }
                    Construct::TypeAlias(name, type_def) => {
                        if temp_types[&name.item].is_some() { continue }

                        let found_type = Type::from_def_temp(&type_def.item, &temp_types);
                        if found_type.clone()?.is_none() { continue }

                        temp_types.insert(name.item.clone(), Some(found_type?.unwrap()));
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

        let mut type_errors: Vec<CheckerError> = Vec::new();

        // Preparation
        for construct in program {
            match &construct.item {
                Construct::Function(Function { name, .. }) => {
                    match &temp_funs[&name.item] {
                        Some(fun) => {
                            funs.insert(name.item.clone(), fun.clone());
                        }
                        None => {
                            type_errors.push(checker_error_message(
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
                            type_errors.push(checker_error_message(
                                format!("Unable to resolve type of type alias \"{}\" because \"{}\" contains a loop", name.item, type_def.item),
                                &name.location))
                        }
                    }
                }
            }
        }

        if let Some(error) = combine_errors(type_errors) {
            return Err(error);
        }

        let mut checker = Checker {
            functions: funs,
            types,
            scope_stack: Vec::new(),
            var_offset: 0,
            arg_offset: 0,
        };

        let mut result = ProgramResult::new();
        let mut checking_errors: Vec<CheckerError> = Vec::new();

        for construct in program {
            if let Construct::Function(f) = &construct.item {
                match checker.check_function(&f) {
                    Ok(p) => {result.insert(f.name.item.clone(), p);}
                    Err(e) => { checking_errors.push(e);}
                }
            }
        }

        if let Some(error) = combine_errors(checking_errors) {
            return Err(error);
        }

        Ok(result)
    }

    fn check_function(&mut self, fun: &Function) -> CheckerResult<(FunctionContext, Body)> {
        self.push_scope();

        for arg in &fun.args {
            self.define_var(Rc::new(RefCell::from(VarDef {
                name: arg.item.0.item.clone(),
                typ: self.get_type(&arg.item.1.item)?,
                location: arg.item.0.location.clone(),
                is_arg: true,
            })));
        }

        let (body, returns) = match self.check_body(&fun.body, fun) {
            Ok(a) => a,
            Err(e) => {
                self.pop_scope();
                return Err(e)
            }
        };

        self.pop_scope();

        if !returns && fun.return_type.is_some() {
            return checker_error(format!("Function \"{}\" is not guaranteed to return", fun.name.item), &fun.name.location)
        }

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
        let mut errors: Vec<CheckerError> = Vec::new();

        self.push_scope();

        for statement in statements {
            match self.check_statement(&statement, &function) {
                Ok((action, fun_returns)) => {
                    body.push(action);
                    returns |= fun_returns;
                }
                Err(e) => errors.push(e),
            }
        }

        self.pop_scope();

        if let Some(error) = combine_errors(errors) {
            return Err(error);
        }

        Ok((body, returns))
    }

    fn check_statement(&mut self, stmt: &Pos<Statement>, function: &Function) -> CheckerResult<(Action, bool)> {
        Ok(match &stmt.item {
            Statement::Declaration { var_name, type_hint, expression } => {
                if let Ok(existing) = self.query_var(&var_name.item, &var_name.location) {
                    return checker_error(format!("Variable \"{}\" is already declared at {}", var_name.item, existing.0.borrow().location), &var_name.location)
                }

                let var = Rc::new(RefCell::new(VarDef {
                    name: var_name.item.clone(),
                    typ: type_hint.clone().map_or(Type::Undefined, |t| self.get_type(&t.item).map_or(Type::Undefined, |t| t)),
                    location: var_name.location.clone(),
                    is_arg: false
                }));

                let offset = self.define_var(var.clone());

                let (found_type, comp) = self.check_expression(expression)?;

                if let Some(expected) = type_hint {
                    let expected = self.get_type(&expected.item)?;
                    if found_type.different_from(&expected) {
                        return checker_error(format!("Conflicting types: expected \"{}\" but got \"{}\"", expected, found_type), &expression.location);
                    }
                }

                var.borrow_mut().typ = found_type;

                (Action::StoreVar(offset, Vec::new(), comp), false)
            }
            Statement::Assignment { target, expression } => {
                let (target_type, var, indices) = self.check_assignment_target(target)?;
                let (found_type, comp) = self.check_expression(expression)?;
                if target_type.different_from(&found_type) {
                    return checker_error(format!("Conflicting types: expected \"{}\" but got \"{}\"", target_type, found_type), &expression.location);
                }
                if var.0.borrow().is_arg {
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
                        return checker_error(format!("Invalid return type: expression expected of type \"{}\"", expected), location);
                    };
                    if found.different_from(&expected) {
                        return checker_error(format!("Invalid return type: function \"{}\" requires \"{}\" but found \"{}\"", function.name.item, expected, found), location);
                    }
                    (Action::Return(Some(comp)), true)
                } else {
                    if let Some((found, _)) = found_type {
                        return checker_error(format!("Invalid return type: function \"{}\" has no return type, but found \"{}\"", function.name.item, found), location);
                    };
                    (Action::Return(None), true)
                }
            }
            Statement::If { condition, then, otherwise } => {
                let (condition_type, comp) = self.check_expression(condition)?;
                if condition_type.different_from(&Type::Boolean) {
                    return checker_error(format!("Expected boolean condition, found \"{}\"", condition_type), &condition.location);
                }

                let (then_body, then_returns) = self.check_body(then, function)?;
                let (otherwise_body, otherwise_returns) = self.check_body(otherwise, function)?;

                (Action::If(comp, then_body, otherwise_body), then_returns && otherwise_returns)
            }
            Statement::While { condition, then } => {
                let (condition_type, comp) = self.check_expression(condition)?;
                if condition_type.different_from(&Type::Boolean) {
                    return checker_error(format!("Expected boolean condition, found \"{}\"", condition_type), &condition.location);
                }

                let (then_body, then_returns) = self.check_body(then, function)?;

                (Action::While(comp, then_body), then_returns)
            }
        })
    }

    fn check_assignment_target(&mut self, target: &Pos<AssignmentTarget>) -> CheckerResult<(Type, (Rc<RefCell<VarDef>>, LocalOffset), Vec<SizedComp>)> {
        match &target.item {
            AssignmentTarget::Index(target, index) => {
                let (target_type, var, mut indices) = self.check_assignment_target(target)?;
                let (index_type, comp) = self.check_expression(index)?;
                if index_type.different_from(&Type::Integer) {
                    return checker_error(format!("Type \"{}\" cannot be indexed by \"{}\"", target_type, index_type), &index.location)
                }
                if let Some(inner) = target_type.get_inner() {
                    if target_type.equivalent_to(&Type::Array(Box::new(inner.clone()))) {
                        indices.push(comp);
                        return Ok((inner, var, indices));
                    }
                }
                checker_error(format!("Type \"{}\" cannot be indexed", target_type), &target.location)
            }
            AssignmentTarget::Dereference(target) => {
                let (target_type, var, mut indices) = self.check_assignment_target(target)?;
                if let Type::Pointer(inner) = target_type {
                    indices.push(sized(Computation::Constant(0), Type::Integer.size()));
                    return Ok((*inner, var, indices));
                }
                checker_error(format!("Type \"{}\" cannot be indexed", target_type), &target.location)
            }
            AssignmentTarget::Variable(name) => {
                let var = self.query_var(&name.item, &name.location)?;
                Ok((var.0.borrow().typ.clone(), var.clone(), Vec::new()))
            }
        }
    }

    fn check_expression(&self, expr: &Pos<Expression>) -> CheckerResult<(Type, SizedComp)> {
        match &expr.item {
            Expression::BinaryOperation(e1, op, e2) => {
                let (type1, comp1) = self.check_expression(e1)?;
                let (type2, comp2) = self.check_expression(e2)?;
                let comp = Computation::Calculation(op.item.clone(), comp1, comp2);
                let both_int = type1.equivalent_to(&Type::Integer) && type2.equivalent_to(&Type::Integer);
                let both_bool = type1.equivalent_to(&Type::Boolean) && type2.equivalent_to(&Type::Boolean);
                match op.item {
                    BinaryOp::Plus | BinaryOp::Minus | BinaryOp::Times | BinaryOp::DividedBy => {
                        if both_int {
                            return Ok((Type::Integer, sized(comp, Type::Integer.size())));
                        }
                    }
                    BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => {
                        if both_int {
                            return Ok((Type::Integer, sized(comp, Type::Integer.size())));
                        }
                        if both_bool {
                            return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                        }
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if type1.equivalent_to(&type2) {
                            return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                        }
                    }
                    BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Lte | BinaryOp::Gte => {
                        if both_int {
                            return Ok((Type::Boolean, sized(comp, Type::Boolean.size())));
                        }
                    }
                }
                checker_error(format!("Cannot perform ({}) operator on \"{}\" and \"{}\"", op.item, type1, type2), &expr.location)
            }
            Expression::UnaryOperation(op, inner_expr) => {
                let (typ, comp) = self.check_expression(inner_expr)?;
                match op.item {
                    UnaryOperator::Minus => {
                        if typ.equivalent_to(&Type::Integer) {
                            return Ok((typ.clone(), sized(Computation::Calculation(
                                BinaryOp::Minus,
                                sized(Computation::Zero, typ.size()),
                                comp
                            ), typ.size())));
                        }
                    }
                    UnaryOperator::Not => {
                        if typ.equivalent_to(&Type::Boolean) {
                            return Ok((typ.clone(), sized(Computation::Calculation(
                                BinaryOp::Xor,
                                sized(Computation::Constant(1), typ.size()),
                                comp
                            ), typ.size())));
                        }
                    }
                    UnaryOperator::Dereference => {
                        if let Some(inner) = typ.get_inner() {
                            if typ.equivalent_to(&Type::Pointer(Box::new(inner.clone()))) {
                                let inner_size = inner.size();
                                return Ok((inner, sized(Computation::Dereference(comp), inner_size)));
                            }
                        }
                    }
                }
                checker_error(format!("Cannot perform ({}) operator on \"{}\"", op.item, typ), &expr.location)
            }
            Expression::Array(values) => {
                let first_expr = values.first().unwrap();
                let (first_type, first_comp) = self.check_expression(first_expr)?;
                let mut contexts = vec![first_comp];
                for (i, value) in values.iter().enumerate().skip(1) {
                    let (other_type, comp) = self.check_expression(value)?;
                    if other_type.different_from(&first_type) {
                        return checker_error(format!(
                            "Array can't have more than one type: first type is \"{}\" but also found \"{}\" at index {}",
                            first_type,
                            other_type,
                            i,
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

                if index_type.different_from(&Type::Integer) {
                    return checker_error(format!("Type \"{}\" cannot be indexed by \"{}\"", expr_type, index_type), &index.location);
                }

                if let Some(inner) = expr_type.get_inner() {
                    if expr_type.equivalent_to(&Type::Array(Box::new(inner.clone()))) {
                        let inner_size = inner.size();
                        return Ok((inner, sized(Computation::Access(comp1, comp2), inner_size)))
                    }
                }

                checker_error(format!("Type \"{}\" cannot be indexed", expr_type), &expr.location)
            }
            Expression::Call(call) => {
                if let (Some(typ), comps) = self.check_call(call)? {
                    let size = typ.size();
                    return Ok((typ, sized(Computation::Call(call.item.0.item.clone(), comps), size)))
                }
                checker_error(format!("Function \"{}\" used in expression, but it has no return type", call.item.0.item), &expr.location)
            }
            Expression::AddressOf(name) => {
                let (var, offset) = self.query_var(&name.item, &name.location)?;
                let typ = Type::Pointer(Box::new(var.borrow().typ.clone()));
                let comp = if var.borrow().is_arg {
                    Computation::AddressOfArg(*offset)
                } else {
                    Computation::AddressOfVar(*offset)
                };
                let size = typ.size();
                Ok((typ, sized(comp, size)))
            }
            Expression::Variable(name) => {
                let (var, offset) = self.query_var(name, &expr.location)?;
                let typ = var.borrow().typ.clone();
                let comp = if var.borrow().is_arg {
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
            if expected_type.different_from(&found_type) {
                return checker_error(format!("Invalid argument type: expected \"{}\" but found \"{}\"", expected_type, found_type), &expr.location);
            }
            comps.push(comp);
        }

        Ok((signature.return_type.clone(), comps))
    }
}

fn combine_errors(errors: Vec<CheckerError>) -> Option<CheckerError> {
    if !errors.is_empty() {
        return Some(errors.join("\n"));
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
    Undefined,
}

//TODO might be better to be Rc<Type> since we copy a LOT
impl Type {
    pub fn size(&self) -> DataSize {
        match self {
            Type::Integer => 1,
            Type::Boolean => 1,
            Type::Character => 1,
            Type::Pointer(_) => 1,
            Type::Array(_) => 1,
            Type::Undefined => 0,
        }
    }

    fn equivalent_to(&self, other: &Type) -> bool {
        self == &Type::Undefined || other == &Type::Undefined || self == other
    }

    fn different_from(&self, other: &Type) -> bool {
        !self.equivalent_to(other)
    }

    fn get_inner(&self) -> Option<Type> {
        Some(match self {
            Type::Pointer(i) => (**i).clone(),
            Type::Array(i) => (**i).clone(),
            Type::Undefined => Type::Undefined,
            _ => return None,
        })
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

    fn from_def_temp(def: &TypeDef, map: &TypeTempMap) -> CheckerResult<Option<Type>> {
        Ok(match def {
            TypeDef::Integer => Some(Type::Integer),
            TypeDef::Boolean => Some(Type::Boolean),
            TypeDef::Character => Some(Type::Character),
            TypeDef::Pointer(inner) => Self::from_def_temp(&inner.item, map)?.map(|t| Type::Pointer(Box::new(t))),
            TypeDef::Array(inner) => Self::from_def_temp(&inner.item, map)?.map(|t| Type::Array(Box::new(t))),
            TypeDef::Custom(name) => {
                match map.get(&name.item) {
                    Some(typ) => typ.clone(),
                    None => return checker_error(format!("Type \"{}\" does not exist", name.item), &name.location),
                }
            },
        })
    }
}

impl Display for Type {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", match self {
           Type::Integer => "int".to_string(),
           Type::Boolean => "bool".to_string(),
           Type::Character => "char".to_string(),
           Type::Pointer(t) => format!("&{}", t),
           Type::Array(t) => format!("[{}]", t),
           Type::Undefined => "undefined".to_string(),
       })
    }
}
