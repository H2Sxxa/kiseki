//! Smoke tests for `kiseki-lsp` diagnostics, completions, hover, and go-to-definition (v0.2).

use kiseki_lsp::{complete_dmk, diagnose_dmk, goto_definition_dmk, hover_dmk};
use lsp_types::{HoverContents, Position, Url};

const SAMPLE_VALID_DMK: &str = r#"shot crimson_orb {
    trajectory: linear(6.0)
    sdf: domain_scale(sphere(0.25), 0.5)
    lifetime: 5.0
    color: rgb(255, 51, 77)
    emissive: 1.8
}

emitter crimson_ring {
    repeat 16 ring(radius: 1.0): alt(crimson_orb)
}

main {
    emit(crimson_ring, at: 0.0)
}
"#;

#[test]
fn diagnostics_report_clean_valid_dmk_and_flag_unprovable_lipschitz() {
    assert!(diagnose_dmk(SAMPLE_VALID_DMK).is_empty());

    let bad_dmk = r#"shot bad_warp {
    trajectory: linear(5.0)
    sdf: warp(sphere(0.3))
    lifetime: 3.0
}
emitter bad_ring {
    repeat 4 ring(radius: 1.0): bad_warp
}
main {
    emit(bad_ring, at: 0.0)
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
    trajectory: arc(radius: 2.0, omega: 90.0, vy: 0.2)
    sdf: sphere(0.2)
    lifetime: 5.0
}

emitter spiral_wave {
    repeat 12 spiral(turns: 1.5, radius_start: 0.5, radius_end: 2.0, dt: 0.05): orbit_orb
}

main {
    phase opening {
        emit(spiral_wave, at: 0.0, repeat: 2, every: 1.0)
    }
}
"#;
    assert!(diagnose_dmk(spell_dmk).is_empty());

    // Hover on `spiral_wave` inside `emit(spiral_wave, ...)` on line 12.
    let hover = hover_dmk(spell_dmk, Position::new(12, 16)).expect("emitter hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(markup.value.contains("emitter `spiral_wave`"));

    // Go-to-definition on `spiral_wave` jumps to line 6 (`emitter spiral_wave {`).
    let uri = Url::parse("file:///spell_demo.dmk").expect("uri");
    let loc = goto_definition_dmk(spell_dmk, &uri, Position::new(12, 16)).expect("emitter def");
    assert_eq!(loc.range.start.line, 6);

    // Trajectory completion includes `arc` and `spline`.
    let traj_completions = complete_dmk("    trajectory: ", Position::new(0, 16));
    assert!(traj_completions.iter().any(|c| c.label == "arc"));
    assert!(traj_completions.iter().any(|c| c.label == "spline"));
}

#[test]
fn completion_hover_and_goto_definition_work_on_declared_shots() {
    // Hover on `crimson_orb` in `alt(crimson_orb)` on line 9 reports Lipschitz bound L <= 2.0000.
    let hover = hover_dmk(SAMPLE_VALID_DMK, Position::new(9, 40)).expect("hover present");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(markup.value.contains("L <= 2.0000"), "hover={}", markup.value);

    // Go-to-definition from `alt(crimson_orb)` jumps to line 0 (`shot crimson_orb {`).
    let uri = Url::parse("file:///test.dmk").expect("valid uri");
    let loc = goto_definition_dmk(SAMPLE_VALID_DMK, &uri, Position::new(9, 40))
        .expect("definition location");
    assert_eq!(loc.range.start.line, 0);
}

#[test]
fn context_aware_semantic_tokens_distinguish_v02_constructs() {
    use kiseki_lsp::{LanguageKind, SemanticTokenKind, semantic_tokens};

    let src = r##"let SPEED = 8.0
extern {
    asset { orb_glow }
}
shot foo : bar {
    asset: orb_glow
    color: cycle([hex("#FF3333"), rgb(51, 204, 255)], freq: 2.0, mode: smooth)
}
behavior my_beh {
    on wall_hit {
        reflect(1.0, 3)
    }
    on exit(player, 2.0) {
        speed_scale(1.0)
        reset()
    }
}
@pose(horizontal)
main(seed = 0.0) {
    for w in 0..=18 {
        emit(foo with my_beh, at: 0.0, repeat: 10)
    }
}"##;

    let tokens = semantic_tokens(src, LanguageKind::Dmk);
    let find = |line: u32, text: &str| -> SemanticTokenKind {
        let line_str = src.lines().nth(line as usize).expect("line");
        let start = line_str.find(text).expect("substring") as u32;
        tokens
            .iter()
            .find(|t| t.line == line && t.start_col == start)
            .unwrap_or_else(|| panic!("missing token for '{text}' on line {line}"))
            .kind
    };

    assert_eq!(find(0, "let"), SemanticTokenKind::Keyword);
    assert_eq!(find(0, "SPEED"), SemanticTokenKind::Title);
    assert_eq!(find(1, "extern"), SemanticTokenKind::Keyword);
    assert_eq!(find(2, "asset"), SemanticTokenKind::Keyword);
    assert_eq!(find(4, "foo"), SemanticTokenKind::Title);
    assert_eq!(find(4, "bar"), SemanticTokenKind::Title);
    assert_eq!(find(5, "asset"), SemanticTokenKind::Attr);
    assert_eq!(find(6, "cycle"), SemanticTokenKind::Built);
    assert_eq!(find(6, "hex"), SemanticTokenKind::Built);
    assert_eq!(find(6, "rgb"), SemanticTokenKind::Built);
    assert_eq!(find(6, "smooth"), SemanticTokenKind::Built);
    assert_eq!(find(8, "behavior"), SemanticTokenKind::Keyword);
    assert_eq!(find(8, "my_beh"), SemanticTokenKind::Title);
    assert_eq!(find(9, "on"), SemanticTokenKind::Keyword);
    assert_eq!(find(9, "wall_hit"), SemanticTokenKind::Built);
    assert_eq!(find(10, "reflect"), SemanticTokenKind::Built);
    assert_eq!(find(13, "speed_scale"), SemanticTokenKind::Built);
    assert_eq!(find(14, "reset"), SemanticTokenKind::Built);
    assert_eq!(find(17, "@pose"), SemanticTokenKind::Keyword);
    assert_eq!(find(17, "horizontal"), SemanticTokenKind::Built);
    assert_eq!(find(18, "main"), SemanticTokenKind::Keyword);
    assert_eq!(find(18, "seed"), SemanticTokenKind::Attr);
    // Ensure `0..=18` splits into two separate Number tokens (`0` and `18`), not one `0..=18` token.
    let range_nums: Vec<(u32, u32)> = tokens
        .iter()
        .filter(|t| t.line == 19 && t.kind == SemanticTokenKind::Number)
        .map(|t| (t.start_col, t.end_col))
        .collect();
    assert_eq!(range_nums.len(), 2);
    assert_eq!(range_nums[0].1 - range_nums[0].0, 1);
    assert_eq!(range_nums[1].1 - range_nums[1].0, 2);
    assert_eq!(find(20, "emit"), SemanticTokenKind::Keyword);
    assert_eq!(find(20, "with"), SemanticTokenKind::Keyword);
    assert_eq!(find(20, "repeat"), SemanticTokenKind::Attr);
}
