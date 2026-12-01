//! Offline SQL classification only; never connects or prints SQL contents.
use std::{path::PathBuf, sync::atomic::AtomicBool};
fn main() -> Result<(), String> {
    let path = PathBuf::from(std::env::args().nth(1).ok_or("SQL path required")?);
    let cancel = AtomicBool::new(false);
    let prepared = turbodbn_services::sql_script::prepare(
        &path,
        turbodbn_core::notebook::SqlDialect::MySql,
        &cancel,
        |_, _| {},
    )?;
    println!(
        "statements={} unsupported={} writes={}",
        prepared.script.statements, prepared.script.unsupported, prepared.script.writes
    );
    let dir = tempfile::tempdir().map_err(|_| "temp directory unavailable")?;
    let note = dir.path().join("inspect.note");
    prepared.publish(&note, &cancel)?;
    let mut reasons = std::collections::BTreeMap::<String, u64>::new();
    let mut maximum = 0;
    let mut offset = 0;
    loop {
        let entries = turbodbn_services::sql_script::issue_page(&note, &prepared.script, offset)?;
        if entries.is_empty() {
            break;
        }
        for entry in &entries {
            *reasons.entry(entry.reason.clone()).or_default() += 1;
            maximum = maximum.max(entry.bytes);
        }
        offset += entries.len() as u64;
    }
    println!("maximum_unsupported_statement_bytes={maximum}");
    for (category, count) in reasons {
        println!("category={category} count={count}");
    }
    Ok(())
}
