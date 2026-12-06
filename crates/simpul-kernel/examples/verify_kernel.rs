//! Live property verification for `simpul-kernel` (`Seq`, `Token`, `Effects`, `StateSlots`,
//! and `CommandRegistry`).

use simpul_kernel::{CommandRegistry, CommandSpec, Effects, Seq, Slot, StateSlots};

static SLOT_A: Slot<u32> = Slot::new();
static SLOT_B: Slot<String> = Slot::new();
static SLOT_C: Slot<Vec<usize>> = Slot::new();

fn check(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg.into()) }
}

fn verify_seq_and_token() -> Result<(), String> {
    let mut seq = Seq::default();
    check(seq.current().is_none(), "fresh Seq::current() must be None")?;
    let mut prev = 0u64;
    for _ in 0..1024 {
        let tok = seq.issue();
        check(tok.get() > 0, "Seq::issue() returned zero Token")?;
        check(
            tok.get() > prev,
            "Seq::issue() was not strictly monotonic before wrap-around",
        )?;
        check(
            seq.current() == Some(tok),
            "Seq::current() did not match last issued Token",
        )?;
        prev = tok.get();
    }
    Ok(())
}

fn verify_effects() -> Result<(), String> {
    for count in 0..=16usize {
        let mut effects = Effects::none();
        check(effects.is_empty(), "Effects::none() must be empty")?;
        for item in 0..count {
            effects.push(item);
            check(!effects.is_empty(), "Effects with items must not be empty")?;
        }
        let collected: Vec<usize> = effects.into_iter().collect();
        let expected: Vec<usize> = (0..count).collect();
        check(
            collected == expected,
            format!("Effects order/count mismatch for count={count}: {collected:?}"),
        )?;
    }

    let mut extended = Effects::two(10u32, 20);
    extended.extend([30, 40]);
    let items: Vec<u32> = extended.into_iter().collect();
    check(
        items == vec![10, 20, 30, 40],
        format!("Effects::extend mismatch: {items:?}"),
    )?;
    Ok(())
}

fn verify_state_slots() -> Result<(), String> {
    let mut slots = StateSlots::new();
    let expected_empty = 0usize;
    check(
        slots.is_empty() && slots.len() == expected_empty,
        "fresh StateSlots must be empty",
    )?;
    check(
        slots.get(&SLOT_A).is_none() && slots.get_mut(&SLOT_A).is_none(),
        "absent slot must return None",
    )?;

    slots.insert(&SLOT_A, 42);
    check(
        !slots.is_empty() && slots.len() == 1 && slots.get(&SLOT_A) == Some(&42),
        "insert failed to populate SLOT_A",
    )?;

    // Replacing an existing slot must not increment len().
    slots.insert(&SLOT_A, 99);
    check(
        slots.len() == 1 && slots.get(&SLOT_A) == Some(&99),
        "replace incremented len() or lost value",
    )?;

    // update() seeds default and increments len() only once.
    let seeded = slots.update(&SLOT_B, |s| {
        s.push_str("hello");
        s.len()
    });
    check(
        seeded == 5 && slots.len() == 2 && slots.get(&SLOT_B).map(String::as_str) == Some("hello"),
        "update() did not seed SLOT_B cleanly",
    )?;
    slots.update(&SLOT_B, |s| s.push_str(" world"));
    check(
        slots.len() == 2 && slots.get(&SLOT_B).map(String::as_str) == Some("hello world"),
        "second update() corrupted len() or value",
    )?;

    slots.update(&SLOT_C, |v| v.extend([1, 2, 3]));
    check(
        slots.len() == 3 && slots.get(&SLOT_C).map(Vec::as_slice) == Some(&[1, 2, 3][..]),
        "SLOT_C update failed",
    )?;
    Ok(())
}

fn verify_command_registry() -> Result<(), String> {
    let mut reg = CommandRegistry::new();
    let specs = [
        CommandSpec {
            id: "a",
            title: "A",
            category: "Cat",
            shortcut: Some("Ctrl+A"),
        },
        CommandSpec {
            id: "b",
            title: "B",
            category: "Cat",
            shortcut: None,
        },
        CommandSpec {
            id: "c",
            title: "C",
            category: "Cat",
            shortcut: Some("Ctrl+C"),
        },
    ];
    for spec in specs {
        check(
            reg.register(spec),
            format!("failed to register {}", spec.id),
        )?;
        check(
            !reg.register(spec),
            format!("duplicate command {} was not rejected", spec.id),
        )?;
    }
    check(
        reg.all().len() == specs.len(),
        "CommandRegistry count mismatch",
    )?;
    for (idx, spec) in specs.iter().enumerate() {
        check(
            reg.all()[idx] == *spec && reg.find(spec.id) == Some(spec),
            format!("CommandRegistry order/lookup mismatch for {}", spec.id),
        )?;
    }
    check(
        reg.find("missing").is_none(),
        "CommandRegistry::find returned Some for unknown id",
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    verify_seq_and_token()?;
    verify_effects()?;
    verify_state_slots()?;
    verify_command_registry()?;
    println!("All simpul-kernel live verification checks PASSED.");
    Ok(())
}
