//! Runs the application's architecture scanner on a source checkout.

use std::io;
use std::path::Path;

#[path = "../../../../crates/iptv-app/tests/app/architecture/counts.rs"]
mod counts;
#[path = "../../../../crates/iptv-app/tests/app/architecture/files.rs"]
mod files;
#[path = "../../../../crates/iptv-app/tests/app/architecture/lex.rs"]
mod lex;
#[path = "../../../../crates/iptv-app/tests/app/architecture/round_two/mod.rs"]
mod round_two;

fn main() -> io::Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [source, round_one, output] = args.as_slice() else {
        return Err(io::Error::other(
            "usage: patina-coupling-scan <source checkout> <round-one lists directory> <output directory>",
        ));
    };
    round_two::write_report(Path::new(source), Path::new(round_one), Path::new(output))
}
