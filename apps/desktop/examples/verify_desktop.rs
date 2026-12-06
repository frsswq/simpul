//! Live CLI property verification and TLA+ conformance trace generation for `simpul-desktop`.

use std::env;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut traces_dir: Option<PathBuf> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--traces" {
            let dir = args
                .next()
                .ok_or_else(|| "missing directory argument after --traces".to_owned())?;
            traces_dir = Some(PathBuf::from(dir));
        } else {
            return Err(format!("unexpected argument: {arg}").into());
        }
    }
    simpul_desktop::verify_desktop_state_machines_with_traces(traces_dir.as_deref())?;
    println!("All simpul-desktop state-machine and camera property checks PASSED.");
    Ok(())
}
