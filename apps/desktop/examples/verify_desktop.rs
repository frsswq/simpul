//! Live CLI property verification for `simpul-desktop` explicit state machines and camera.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    simpul_desktop::verify_desktop_state_machines()?;
    println!("All simpul-desktop state-machine and camera property checks PASSED.");
    Ok(())
}
