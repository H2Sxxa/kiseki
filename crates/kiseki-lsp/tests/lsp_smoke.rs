//! Smoke tests for `kiseki-lsp` diagnostics, completions, hover, and go-to-definition.

use kiseki_lsp::{complete_dmk, diagnose_dmk, goto_definition_dmk, hover_dmk};
use tower_lsp::lsp_types::{HoverContents, Position, Url};

const SAMPLE_VALID_DMK: &str = r#"shot crimson_orb {
    trajectory: linear(0, 0, 0; 6.0, 0.0, 0.0)
    sdf: domain_scale(sphere(0.25), 0.5)
    lifetime: 5.0
    color: 1.0, 0.2, 0.3, 1.0
    emissive: 1.8
    atlas: 1
}

repeat 16 ring(radius: 1.0, t_birth: 0.0) {
    alt(crimson_orb)
}
"#;

#[test]
fn diagnostics_report_clean_valid_dmk_and_flag_unprovable_lipschitz() {
    assert!(diagnose_dmk(SAMPLE_VALID_DMK).is_empty());

    let bad_dmk = r#"shot bad_warp {
    trajectory: linear(0, 0, 0; 5, 0, 0)
    sdf: warp(sphere(0.3))
    lifetime: 3.0
}
repeat 4 ring(radius: 1.0, t_birth: 0.0) {
    emit(bad_warp)
}
"#;
    let diags = diagnose_dmk(bad_dmk);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].range.start.line, 2);
    assert!(diags[0].message.contains("unprovable Lipschitz bound"));
    assert!(
        diags[0].message.contains("Hint:"),
        "expected actionable diagnostic hint, got: {}",
        diags[0].message
    );
}

#[test]
fn lsp_supports_spell_emitter_arc_and_spline_features() {
    let spell_dmk = r#"shot orbit_orb {
    trajectory: arc(0, 0, 0; 2.0; 0.0; 90.0; 0.2)
    sdf: sphere(0.2)
    lifetime: 5.0
}

emitter spiral_wave {
    repeat 12 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.0, dt: 0.05) {
        emit(orbit_orb)
    }
}

spell demo_card {
    duration: 10.0
    phase opening {
        emit spiral_wave(at: 0.0, repeat: 2, every: 1.0)
    }
}
"#;
    assert!(diagnose_dmk(spell_dmk).is_empty());

    // Hover on `spiral_wave` inside `emit spiral_wave(...)` on line 15.
    let hover = hover_dmk(spell_dmk, Position::new(15, 16)).expect("emitter hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(markup.value.contains("emitter `spiral_wave`"));

    // Go-to-definition on `spiral_wave` jumps to line 6 (`emitter spiral_wave {`).
    let uri = Url::parse("file:///spell_demo.dmk").expect("uri");
    let loc = goto_definition_dmk(spell_dmk, &uri, Position::new(15, 16)).expect("emitter def");
    assert_eq!(loc.range.start.line, 6);

    // Trajectory completion includes `arc` and `spline`.
    let traj_completions = complete_dmk("    trajectory: ", Position::new(0, 16));
    assert!(traj_completions.iter().any(|c| c.label == "arc"));
    assert!(traj_completions.iter().any(|c| c.label == "spline"));
}

#[test]
fn completion_hover_and_goto_definition_work_on_declared_shots() {
    // Inside `alt(` on line 10, completion suggests `crimson_orb`.
    let completions = complete_dmk(SAMPLE_VALID_DMK, Position::new(10, 8));
    assert!(completions.iter().any(|c| c.label == "crimson_orb"));

    // Hover on `crimson_orb` in `alt(crimson_orb)` reports statically derived Lipschitz bound L <= 2.0000.
    let hover = hover_dmk(SAMPLE_VALID_DMK, Position::new(10, 10)).expect("hover present");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(markup.value.contains("L <= 2.0000"), "hover={}", markup.value);

    // Go-to-definition from `alt(crimson_orb)` jumps to line 0 (`shot crimson_orb {`).
    let uri = Url::parse("file:///test.dmk").expect("valid uri");
    let loc = goto_definition_dmk(SAMPLE_VALID_DMK, &uri, Position::new(10, 10))
        .expect("definition location");
    assert_eq!(loc.range.start.line, 0);
}
