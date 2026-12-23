use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Instant;

mod lexer;
mod parser;
mod ast;
mod ir_linear;
mod analysis;
mod ir_linear_generator;
mod ir_tree;
mod common;

fn main() {
    let now = Instant::now();

    let file_name = "code.txt";
    let code = read_file(file_name);
    let path = Path::new(file_name).display().to_string();
    let result = lexer::process(code.as_str(), &path);

    println!("\n --- compiler output ---");

    let tokens = match result {
        Ok(tokens) => tokens,
        Err(error) => {
            eprintln!("Unexpected character: \"{}\" at {}:{}",
                      error.state.remaining.chars().next().unwrap(),
                      error.state.line,
                      error.state.column);
            return;
        }
    };

    // for token in &tokens {
    //     println!("{:?}", token);
    // }

    let mut state = parser::ParseState::new(tokens);
    let program = match parser::parse_program(&mut state, &path) {
        Ok(program) => program.item,
        Err(error) => {
            eprintln!("Parsing error: {error}");
            return;
        }
    };

    // println!("AST:\n{:#?}", program);

    let result = match analysis::Checker::check_program(&program) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{error}");
            return;
        }
    };

    println!("{:#?}", result);

    println!("No errors found");

    println!("{:?}", now.elapsed());
}

fn read_file(name: &str) -> String {
    let path = Path::new(name);
    let display = path.display();

    let mut file = match File::open(&path) {
        Err(why) => panic!("couldn't open {}: {}", display, why),
        Ok(file) => file,
    };

    let mut text = String::new();

    if let Err(why) = file.read_to_string(&mut text) {
        panic!("couldn't read {}: {}", display, why);
    }

    text
}