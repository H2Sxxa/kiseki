//! Smoke tests for `kiseki-cli` offline `compile`, `check`, and `inspect` subcommands.

use std::fs;

use kiseki_cli::{CliError, check_file, compile_file, inspect_file, run_cli};
use kiseki_ir::CURRENT_SCHEMA_VERSION;

#[test]
fn cli_compile_check_and_inspect_roundtrip_on_spell_demo() {
    let demo_path =
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/spells/spell_demo.dmk"
        ));

    let check_out = check_file(&demo_path).expect("check spell_demo.dmk");
    assert!(check_out.starts_with("ok "));
    assert!(check_out.contains(&format!("schema {CURRENT_SCHEMA_VERSION}")));

    let out_kir = std::env::temp_dir().join("kiseki_cli_smoke_spell_demo.kir");
    let compile_out = compile_file(&demo_path, &out_kir).expect("compile spell_demo.dmk");
    assert!(compile_out.contains("compiled "));
    assert!(out_kir.exists());

    let inspect_out = inspect_file(&out_kir).expect("inspect compiled .kir");
    assert!(inspect_out.contains(&format!("schema: {CURRENT_SCHEMA_VERSION}")));
    assert!(inspect_out.contains("arc=4, hermite=12)"));

    let _ = fs::remove_file(&out_kir);
}

#[test]
fn cli_reports_actionable_hint_on_unprovable_lipschitz_and_usage_errors() {
    let bad_dmk = std::env::temp_dir().join("kiseki_cli_smoke_bad_warp.dmk");
    fs::write(
        &bad_dmk,
        "shot bad {\n    trajectory: static(0, 0, 0)\n    sdf: warp(sphere(0.2))\n}\n",
    )
    .expect("write bad dmk");

    let err = check_file(&bad_dmk).expect_err("must reject unprovable warp");
    let _ = fs::remove_file(&bad_dmk);
    assert!(matches!(err, CliError::Compile { ref message } if message.contains("Hint:")));

    let usage_err = run_cli(&[]).expect_err("empty args must fail with usage");
    assert!(matches!(usage_err, CliError::Usage(_)));
}
