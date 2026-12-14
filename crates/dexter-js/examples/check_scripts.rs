//! Developer harness for trusted comparison scripts. Input programs are
//! separated by NUL bytes. Each prints one line: its last console line with
//! backslashes and newlines escaped, or the error text.
use dexter_js::Runtime;
use std::io::{self, Read};

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    for source in input.split('\0').filter(|s| !s.is_empty()) {
        let mut runtime = Runtime::default();
        let line = match runtime.run(source) {
            Ok(()) => runtime.log().to_owned(),
            Err(error) => format!("Error: {error}"),
        };
        println!("{}", line.replace('\\', "\\\\").replace('\n', "\\n"));
    }
    Ok(())
}
