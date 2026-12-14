//! Developer harness for one trusted comparison script per input line.
use dexter_js::Runtime;
use std::io::{self, BufRead};

fn main() -> io::Result<()> {
    for source in io::stdin().lock().lines() {
        let mut runtime = Runtime::default();
        match runtime.run(&source?) {
            Ok(()) => println!("{}", runtime.log()),
            Err(error) => println!("Error: {error}"),
        }
    }
    Ok(())
}
