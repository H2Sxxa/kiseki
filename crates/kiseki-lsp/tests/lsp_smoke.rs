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
    assert_eq!(find(20, "foo"), SemanticTokenKind::Title);
    assert_eq!(find(20, "my_beh"), SemanticTokenKind::Title);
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

#[test]
fn context_aware_completions_and_signature_help_cover_v02_slots() {
    use kiseki_lsp::{signature_help_dmk, strip_lsp_snippet};

    let src = r#"extern {
    asset {
        knife
    }
    tag { living, caster }
}
let KNIFE_SPEED = 30.0
fn polar(r, deg) = (r * cos_deg(deg), 0.0, r * sin_deg(deg))
shot base_knife {
    trajectory: linear(vel: )
    color: 
    hit: 
    asset: 
}
shot child_knife : 
behavior split_beh(t_split) {
    on time(t_split) {
        homing()
    }
}
emitter dragon_ring {
    repeat 16 
    repeat 16 ring(radius: 1.5): 
}
@pose(
main(seed = 0.0) {
    phase sweep {
        let familiar = base_knife with 
        for w in 0..18 {
            let at_t = w * 0.25
            let pos = polar(2.0, w * 10.0)
            let px = pos.
            emit(, at: at_t)
            emit(familiar, at: )
            emit(familiar, )
        }
    }
}
"#;

    let labels = |line: u32, col: u32| -> Vec<String> {
        complete_dmk(src, Position::new(line, col))
            .into_iter()
            .map(|c| c.label)
            .collect()
    };

    // Multi-line `extern { asset { ... } }` suggests studio assets not yet imported.
    let ext_assets = labels(2, 8);
    assert!(ext_assets.contains(&"orb".to_owned()));
    assert!(!ext_assets.contains(&"knife".to_owned()));

    // Inside `trajectory: linear(vel: )` -> value expression (KNIFE_SPEED, polar, sin_deg), NOT `linear`/`arc`.
    let linear_val = labels(9, 28);
    assert!(linear_val.contains(&"KNIFE_SPEED".to_owned()));
    assert!(linear_val.contains(&"polar".to_owned()));
    assert!(!linear_val.contains(&"arc".to_owned()));

    // `color: ` suggests color constructors & `cycle`.
    let color_vals = labels(10, 11);
    assert!(color_vals.contains(&"hsv".to_owned()));
    assert!(color_vals.contains(&"cycle".to_owned()));

    // `hit: ` suggests enum values.
    let hit_vals = labels(11, 9);
    assert!(hit_vals.contains(&"despawn".to_owned()));
    assert!(hit_vals.contains(&"pierce".to_owned()));

    // `shot child_knife : ` suggests declared shots.
    let inherit_vals = labels(14, 19);
    assert!(inherit_vals.contains(&"base_knife".to_owned()));

    // `homing()` first arg suggests extern tags (`living`, `caster`).
    let homing_vals = labels(17, 15);
    assert!(homing_vals.contains(&"living".to_owned()));

    // `repeat 16 ` suggests shapes including v0.2 `star`, `helix`, `grid`, `sphere`.
    let shape_vals = labels(21, 14);
    assert!(shape_vals.contains(&"ring".to_owned()));
    assert!(shape_vals.contains(&"star".to_owned()));
    assert!(shape_vals.contains(&"helix".to_owned()));

    // `repeat 16 ring(radius: 1.5): ` suggests shots and `alt`, NOT ring params.
    let target_vals = labels(22, 33);
    assert!(target_vals.contains(&"base_knife".to_owned()));
    assert!(target_vals.contains(&"alt".to_owned()));
    assert!(!target_vals.contains(&"radius".to_owned()));

    // `@pose(` suggests pose modes.
    let pose_vals = labels(24, 6);
    assert!(pose_vals.contains(&"horizontal".to_owned()));

    // `with ` suggests declared behaviors & inline behavior.
    let with_vals = labels(27, 39);
    assert!(with_vals.contains(&"split_beh".to_owned()));

    // `pos.` suggests Vec3 components x, y, z.
    let member_vals = labels(31, 25);
    assert_eq!(member_vals, vec!["x", "y", "z"]);

    // `emit(` first arg suggests emitters, shots, and local `let familiar`.
    let emit_target = labels(32, 17);
    assert!(emit_target.contains(&"dragon_ring".to_owned()));
    assert!(emit_target.contains(&"familiar".to_owned()));

    // `emit(familiar, at: )` is in value position -> suggests scoped vars `at_t`, `w`, `seed`, `KNIFE_SPEED`.
    let emit_at_val = labels(33, 31);
    assert!(emit_at_val.contains(&"at_t".to_owned()));
    assert!(emit_at_val.contains(&"w".to_owned()));
    assert!(emit_at_val.contains(&"seed".to_owned()));
    assert!(!emit_at_val.contains(&"every".to_owned()));

    // `emit(familiar, )` is in named-arg key position -> suggests `at`, `repeat`, `every`, etc.
    let emit_keys = labels(34, 27);
    assert!(emit_keys.contains(&"at".to_owned()));
    assert!(emit_keys.contains(&"repeat".to_owned()));
    assert!(emit_keys.contains(&"every".to_owned()));

    // Signature help inside `emit(familiar, at: )` identifies `emit` and highlights `at`.
    let sig = signature_help_dmk(src, Position::new(33, 31)).expect("signature help for emit");
    assert!(sig.signatures[0].label.contains("emit"));
    assert_eq!(sig.active_parameter, Some(0));

    // `strip_lsp_snippet` handles choice placeholders `${1|look,horizontal,world|}`.
    assert_eq!(strip_lsp_snippet("@pose(${1|look,horizontal,world|})"), "@pose(look)");
}

#[test]
fn typed_parameter_lsp_tokens_completions_and_signature_help() {
    use kiseki_lsp::{LanguageKind, SemanticTokenKind, semantic_tokens, signature_help_dmk};

    let src = "\
extern {
    asset { knife, orb }
    tag { living }
}
let PALETTE: list<color> = [hsv(200.0, 0.9, 1.0)]
fn orbit(r: num) -> vec3 = (r, 0.0, 0.0)
shot bullet(mesh: asset = orb, col: color = hsv(200.0, 0.9, 1.0)) {
    trajectory: linear(6.0)
    sdf: sphere(0.2)
    lifetime: 2.0
    color: col
    asset: mesh
}
behavior slow(target: tag = living) {
    on time(0.5) { homing(target, 8.0) }
}
emitter wave(s: shot, b: behavior) {
    repeat 4 ring(1.0): s with b
}
main(intensity: num = 1.0) {
    emit(wave(bullet(mesh: ), slow(target: )), at: 0.0)
}
";
    // Type annotations in `fn`, `shot`, `let` are tokenized as `Title` (mapped to LSP TYPE).
    let toks = semantic_tokens(src, LanguageKind::Dmk);
    let line_has_type = |line: u32, text: &str| {
        let src_line = src.lines().nth(line as usize).unwrap();
        toks.iter().any(|t| {
            t.line == line
                && t.kind == SemanticTokenKind::Title
                && &src_line[t.start_col as usize..t.end_col as usize] == text
        })
    };
    assert!(line_has_type(4, "list"));
    assert!(line_has_type(4, "color"));
    assert!(line_has_type(5, "num"));
    assert!(line_has_type(5, "vec3"));
    assert!(line_has_type(6, "asset"));
    assert!(line_has_type(6, "color"));

    // Type-aware call-site completions for `mesh: ` (asset) and `target: ` (tag).
    let mesh_labels: Vec<String> = complete_dmk(src, Position::new(20, 27))
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(mesh_labels.contains(&"knife".to_owned()));
    assert!(mesh_labels.contains(&"orb".to_owned()));
    assert!(!mesh_labels.contains(&"living".to_owned()));

    let tag_labels: Vec<String> = complete_dmk(src, Position::new(20, 43))
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(tag_labels.contains(&"living".to_owned()));
    assert!(!tag_labels.contains(&"knife".to_owned()));

    // Signature help resolves named argument `col` on typed `bullet(mesh: asset = orb, col: color = hsv(...))`.
    let sig = signature_help_dmk(src, Position::new(20, 27)).expect("signature help for bullet");
    assert_eq!(sig.active_parameter, Some(0));
    assert!(sig.signatures[0].label.contains("mesh: asset = orb"));

    // Type annotation completion slots.
    let type_slot_src = "shot s(a: \nfn f(x: \nfn g(x: num) -> \nmain(seed: \n";
    let shot_types: Vec<String> = complete_dmk(type_slot_src, Position::new(0, 10))
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(shot_types.contains(&"color".to_owned()));
    assert!(shot_types.contains(&"list<T>".to_owned()));

    let fn_types: Vec<String> = complete_dmk(type_slot_src, Position::new(2, 16))
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(fn_types.contains(&"vec3".to_owned()));
    assert!(!fn_types.contains(&"shot".to_owned()));

    let main_types: Vec<String> = complete_dmk(type_slot_src, Position::new(3, 11))
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert!(main_types.contains(&"num".to_owned()));
    assert!(!main_types.contains(&"vec3".to_owned()));
}
