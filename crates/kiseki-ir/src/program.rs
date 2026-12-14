//! Deterministic binary `.kir` program model and little-endian codec.

use crate::bytecode::{KIR_MAGIC, validate_magic};
use crate::error::IrError;
use crate::math::Vec3;
use crate::sdf::{LipschitzBound, SdfNode, SdfPrimitive, ValidatedSdf};
use crate::trajectory::TrajectoryPrimitive;
use crate::version::{CURRENT_SCHEMA_VERSION, ProgramHeader, SchemaVersion};

/// Fixed byte size of the `.kir` prefix: 4B magic + 6B schema + 4B payload length.
pub const KIR_HEADER_BYTES: usize = 14;

const TRAILER_TAG_SPAWN_ORIGIN_TIMES: u8 = 1;
const TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS: u8 = 2;
const TRAILER_TAG_TEMPLATE_ATTACH: u8 = 3;
const TRAILER_TAG_TEMPLATE_TRIGGERS: u8 = 4;
const TRAILER_TAG_TEMPLATE_COLOR_CYCLES: u8 = 5;

/// Interpolation mode for a closed-form periodic [`ColorCycle`].
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ColorCycleMode {
    /// Smoothly interpolate between consecutive palette stops.
    #[default]
    Smooth = 0,
    /// Hard-step switch between consecutive palette stops (ideal for warning strobe/flash).
    Step = 1,
}

impl ColorCycleMode {
    fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Smooth),
            1 => Ok(Self::Step),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown ColorCycleMode tag",
            }),
        }
    }
}

/// Closed-form periodic multi-color palette evaluated in `O(1)` time from local segment time `dt`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorCycle {
    /// Up to 4 linear RGBA palette stops (active entries: `0..count as usize`).
    pub colors: [[f32; 4]; 4],
    /// Number of active colors in `colors` (`2..=4`).
    pub count: u8,
    /// Full palette cycles per second (`> 0.0`).
    pub freq_hz: f32,
    /// Interpolation style (`Smooth` or `Step`).
    pub mode: ColorCycleMode,
}

/// Host-agnostic logical tag filter supporting both positive and excluded tags
/// (e.g. `living & !caster & !ally`), resolved to 64-bit masks once at load time.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TagFilter {
    /// Logical tags that an entity MUST carry.
    pub include: Vec<String>,
    /// Logical tags that an entity MUST NOT carry.
    pub exclude: Vec<String>,
}

/// Boundary transition direction for a proximity sensor trigger.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ProximityKind {
    /// Fires when matching entity count transitions from `0` to `>= 1` within `radius`.
    Enter = 0,
    /// Fires when matching entity count transitions from `>= 1` to `0` beyond `radius + hysteresis`.
    Exit = 1,
}

impl ProximityKind {
    fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Enter),
            1 => Ok(Self::Exit),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown ProximityKind tag",
            }),
        }
    }
}

/// Appearance modification applied when a [`TriggerPatch`] fires.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AppearancePatch {
    /// Keep the current segment's appearance unchanged.
    #[default]
    Keep,
    /// Switch to a static linear RGBA color (clears any active [`ColorCycle`]).
    SetColor([f32; 4]),
    /// Switch to a closed-form periodic [`ColorCycle`].
    SetCycle(ColorCycle),
    /// Restore the unit's original birth-time appearance program.
    RestoreBase,
}

/// Lifecycle action applied when a [`TriggerPatch`] fires.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LifecycleAction {
    /// Continue flying with the patched trajectory and appearance.
    #[default]
    Continue = 0,
    /// Terminate the unit at the trigger timestamp (`t_kill`).
    Kill = 1,
}

impl LifecycleAction {
    fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Continue),
            1 => Ok(Self::Kill),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown LifecycleAction tag",
            }),
        }
    }
}

/// Dynamic attribute patch applied atomically via Copy-on-Time-Split when a trigger fires.
///
/// Freely modifies kinematic properties (`speed_scale`, `angular_scale`, `angular_velocity_rad`,
/// `acceleration`), visual properties (`appearance`, `emissive`), or lifecycle (`lifecycle`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TriggerPatch {
    /// Optional speed multiplier relative to the unit's original base speed (e.g. `0.25` slow, `1.0` restore).
    pub speed_scale: Option<f64>,
    /// Optional angular velocity multiplier for orbital `CircularArc` trajectories (modifies angular momentum).
    pub angular_scale: Option<f64>,
    /// Optional explicit angular velocity override in radians/second for `CircularArc` trajectories.
    pub angular_velocity_rad: Option<f64>,
    /// Optional constant acceleration vector `(ax, ay, az)` applied from the split timestamp.
    pub acceleration: Option<Vec3>,
    /// Appearance transition (`Keep`, `SetColor`, `SetCycle`, or `RestoreBase`).
    pub appearance: AppearancePatch,
    /// Optional emissive intensity override.
    pub emissive: Option<f32>,
    /// Lifecycle action (`Continue` or `Kill`).
    pub lifecycle: LifecycleAction,
}

/// Declarative trigger combinator attached to a [`CurveTemplate`] (Corollary 7.2).
///
/// Trigger firings execute deterministic Copy-on-Time-Split transitions recorded into
/// `ReplayLog`, preserving Axiom I immutability and bit-identical replay.
#[derive(Clone, Debug, PartialEq)]
pub enum TriggerRule {
    /// Reflect velocity off an SDF wall surface upon `wall_hit` (`v' = v - (1 + e)(v·n)n`),
    /// performing Copy-on-Time-Split up to `max_bounces` times.
    WallReflect {
        /// Coefficient of restitution (`>= 0.0`, e.g. `1.0` for perfectly elastic bounce).
        restitution: f64,
        /// Maximum number of reflections before wall impact terminates the unit.
        max_bounces: u32,
    },
    /// Re-aim a unit toward a snapshot-tracked host entity tag at `at_local_t` seconds
    /// after birth.
    Homing {
        /// Local elapsed time after birth (`> 0.0`) at which the re-aim split fires.
        at_local_t: f64,
        /// Target entity tag resolved from the host's `EntitySnapshot` log (e.g. `"player"`).
        target_tag: String,
        /// Outgoing linear speed in world units per second (`> 0.0`).
        speed: f64,
    },
    /// Fires on entering or exiting the proximity radius of any entity matching `filter`,
    /// applying `patch` via deterministic Copy-on-Time-Split (aggregate `in_zone` + hysteresis).
    Proximity {
        /// `Enter` or `Exit`.
        kind: ProximityKind,
        /// Logical tag filter (`include` & `!exclude`), resolved to 64-bit masks at load time.
        filter: TagFilter,
        /// Sensing radius in world units (`> 0.0`).
        radius: f64,
        /// Dynamic trajectory & appearance patch applied on transition.
        patch: TriggerPatch,
    },
    /// Fires once at local elapsed time `at_local_t` after birth, applying any kinematic,
    /// visual, or lifecycle [`TriggerPatch`] (e.g. time-stop `speed_scale: 0.0`, re-accel, color shift).
    TimedPatch {
        /// Local elapsed time after birth (`> 0.0`) at which the patch fires.
        at_local_t: f64,
        /// Dynamic trajectory, appearance, or lifecycle patch.
        patch: TriggerPatch,
    },
}

/// Per-shot coordinate attachment policy controlling how spawned units bind to a host anchor.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum AttachMode {
    /// Inherit the spell-level [`ProgramOrigin`] supplied by the host at load time.
    #[default]
    Default = 0,
    /// Sample the resolved anchor once at emission time (`t_origin`/`t_birth`), then fly freely.
    Spawn = 1,
    /// Continuously follow the resolved live anchor transform after birth.
    Follow = 2,
    /// Ignore any moving anchor and spawn directly in world coordinates.
    World = 3,
}

impl AttachMode {
    fn from_tag(tag: u8) -> Result<Self, IrError> {
        match tag {
            0 => Ok(Self::Default),
            1 => Ok(Self::Spawn),
            2 => Ok(Self::Follow),
            3 => Ok(Self::World),
            _ => Err(IrError::InvalidBytecode {
                reason: "unknown template AttachMode tag",
            }),
        }
    }
}

/// Shared curve, SDF, and visual template referenced by one or more [`SpawnInstance`] entries.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveTemplate {
    /// Base closed-form trajectory evaluated from local segment time `tau`.
    pub trajectory: TrajectoryPrimitive,
    /// Validated 3D SDF hitbox with proven upper Lipschitz bound.
    pub sdf: ValidatedSdf,
    /// Conservative bounding radius for spatial hashing and broad-phase sweeps.
    pub bounding_radius: f64,
    /// Natural segment lifetime duration (`>= 0.0`, or `f64::INFINITY`).
    pub lifetime: f64,
    /// Base linear RGBA color.
    pub color_rgba: [f32; 4],
    /// Base emissive intensity.
    pub emissive: f32,
    /// Host texture atlas identifier (used directly when `asset_symbol` is `None`).
    pub atlas_id: u32,
    /// Optional symbolic asset name declared in [`BindingManifest`] and resolved via host
    /// bindings at load time (zero hot-path cost).
    pub asset_symbol: Option<String>,
    /// Per-template coordinate attachment policy (`Default` inherits the spell-level origin).
    pub attach_mode: AttachMode,
    /// Optional symbolic anchor name (`BindingKind::Anchor`) resolved via host bindings at load time.
    pub anchor_symbol: Option<String>,
    /// Declarative trigger rules (e.g. `on wall_hit: reflect(...)`, `on enter(...) { ... }`).
    pub triggers: Vec<TriggerRule>,
    /// Optional closed-form periodic multi-color / flash palette evaluated in `O(1)` time.
    pub color_cycle: Option<ColorCycle>,
}

/// Lightweight per-instance spawn referencing a shared [`CurveTemplate`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnInstance {
    /// Index into [`KirProgram::templates`].
    pub template_id: u32,
    /// Inclusive birth timestamp in global simulation seconds.
    pub t_birth: f64,
    /// Optional timestamp at which a birth-sampled program origin anchor is evaluated.
    ///
    /// When `None`, the anchor is sampled at [`Self::t_birth`]. Multi-segment lowered curves
    /// (such as baked `spline(...)` continuation segments) set this to the shot's original
    /// emission timestamp so every segment shares one continuous origin frame.
    pub t_origin: Option<f64>,
    /// World-space translation offset applied to the template trajectory origin.
    pub position_offset: Vec3,
    /// Yaw rotation in radians around the +Y axis applied to trajectory velocity/acceleration.
    pub yaw_rad: f64,
    /// Collision group bitmask.
    pub collision_group: u32,
    /// Collision filter bitmask.
    pub collision_mask: u32,
}

impl SpawnInstance {
    /// Returns the global simulation timestamp at which a birth-sampled origin anchor
    /// should be evaluated for this instance.
    pub fn origin_sample_time(&self) -> f64 {
        self.t_origin.unwrap_or(self.t_birth)
    }
}

/// Static resource or configuration binding category declared in a `.kir` manifest.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BindingKind {
    /// Static world-space anchor reference.
    Anchor = 0,
    /// Symbolic visual asset reference resolved by the host/renderer.
    Asset = 1,
    /// Symbolic material schema reference.
    Material = 2,
    /// Static load-time scalar parameter (for example difficulty or speed multiplier).
    Parameter = 3,
}

/// Single static binding requirement emitted in [`BindingManifest`].
#[derive(Clone, Debug, PartialEq)]
pub struct BindingEntry {
    /// Binding category.
    pub kind: BindingKind,
    /// Author-chosen opaque symbol name.
    pub symbol: String,
    /// `true` if the host must explicitly supply this binding; `false` if optional.
    pub required: bool,
    /// Explicit deterministic fallback value when `required == false` (`None` when required).
    pub default_value: Option<f64>,
}

/// Static capability and resource contract emitted by `kiseki-dsl` and validated
/// atomically by the host loader before activating a `.kir` program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BindingManifest {
    /// Declared static resource and parameter bindings.
    pub bindings: Vec<BindingEntry>,
    /// Required entity tags that the host's snapshot pipeline must support.
    pub required_tags: Vec<String>,
}

/// Versioned, self-contained `.kir` simulation program.
#[derive(Clone, Debug, PartialEq)]
pub struct KirProgram {
    /// Schema version written into the `.kir` header.
    pub schema: SchemaVersion,
    /// Deduplicated curve/SDF templates (enabling isomorphic `Repeat` branch folding).
    pub templates: Vec<CurveTemplate>,
    /// Lightweight spawn instances referencing `templates`.
    pub spawns: Vec<SpawnInstance>,
    /// Static resource bindings and required entity tags validated at load time.
    pub manifest: BindingManifest,
}

impl KirProgram {
    /// Creates a new program tagged with [`CURRENT_SCHEMA_VERSION`] and an empty [`BindingManifest`].
    pub fn new(templates: Vec<CurveTemplate>, spawns: Vec<SpawnInstance>) -> Self {
        Self::with_manifest(templates, spawns, BindingManifest::default())
    }

    /// Creates a new program tagged with [`CURRENT_SCHEMA_VERSION`] and an explicit [`BindingManifest`].
    pub fn with_manifest(
        templates: Vec<CurveTemplate>,
        spawns: Vec<SpawnInstance>,
        manifest: BindingManifest,
    ) -> Self {
        Self {
            schema: CURRENT_SCHEMA_VERSION,
            templates,
            spawns,
            manifest,
        }
    }

    /// Encodes this program into deterministic little-endian `.kir` binary bytes.
    pub fn encode(&self) -> Result<Vec<u8>, IrError> {
        let mut payload = Vec::new();
        write_u32(&mut payload, self.templates.len())?;
        for tpl in &self.templates {
            encode_trajectory(&mut payload, &tpl.trajectory);
            encode_sdf_node(&mut payload, tpl.sdf.node());
            write_f64(&mut payload, tpl.bounding_radius);
            write_f64(&mut payload, tpl.lifetime);
            for c in tpl.color_rgba {
                write_f32(&mut payload, c);
            }
            write_f32(&mut payload, tpl.emissive);
            payload.extend_from_slice(&tpl.atlas_id.to_le_bytes());
        }

        write_u32(&mut payload, self.spawns.len())?;
        for spawn in &self.spawns {
            if (spawn.template_id as usize) >= self.templates.len() {
                return Err(IrError::InvalidBytecode {
                    reason: "spawn template_id out of range",
                });
            }
            payload.extend_from_slice(&spawn.template_id.to_le_bytes());
            write_f64(&mut payload, spawn.t_birth);
            write_vec3(&mut payload, spawn.position_offset);
            write_f64(&mut payload, spawn.yaw_rad);
            payload.extend_from_slice(&spawn.collision_group.to_le_bytes());
            payload.extend_from_slice(&spawn.collision_mask.to_le_bytes());
        }

        encode_manifest(&mut payload, &self.manifest)?;

        let origin_overrides: Vec<(u32, f64)> = self
            .spawns
            .iter()
            .enumerate()
            .filter_map(|(idx, s)| s.t_origin.map(|t| (idx as u32, t)))
            .collect();
        if !origin_overrides.is_empty() {
            payload.push(TRAILER_TAG_SPAWN_ORIGIN_TIMES);
            write_u32(&mut payload, origin_overrides.len())?;
            for (idx, t_origin) in origin_overrides {
                if !t_origin.is_finite() {
                    return Err(IrError::InvalidBytecode {
                        reason: "spawn t_origin is non-finite",
                    });
                }
                payload.extend_from_slice(&idx.to_le_bytes());
                write_f64(&mut payload, t_origin);
            }
        }

        let asset_overrides: Vec<(u32, &str)> = self
            .templates
            .iter()
            .enumerate()
            .filter_map(|(idx, tpl)| tpl.asset_symbol.as_deref().map(|s| (idx as u32, s)))
            .collect();
        if !asset_overrides.is_empty() {
            payload.push(TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS);
            write_u32(&mut payload, asset_overrides.len())?;
            for (idx, symbol) in asset_overrides {
                payload.extend_from_slice(&idx.to_le_bytes());
                write_string(&mut payload, symbol)?;
            }
        }

        let attach_overrides: Vec<(u32, AttachMode, Option<&str>)> = self
            .templates
            .iter()
            .enumerate()
            .filter(|(_, tpl)| {
                tpl.attach_mode != AttachMode::Default || tpl.anchor_symbol.is_some()
            })
            .map(|(idx, tpl)| (idx as u32, tpl.attach_mode, tpl.anchor_symbol.as_deref()))
            .collect();
        if !attach_overrides.is_empty() {
            payload.push(TRAILER_TAG_TEMPLATE_ATTACH);
            write_u32(&mut payload, attach_overrides.len())?;
            for (idx, mode, symbol) in attach_overrides {
                payload.extend_from_slice(&idx.to_le_bytes());
                payload.push(mode as u8);
                match symbol {
                    Some(sym) => {
                        payload.push(1);
                        write_string(&mut payload, sym)?;
                    }
                    None => payload.push(0),
                }
            }
        }

        let trigger_overrides: Vec<(u32, &[TriggerRule])> = self
            .templates
            .iter()
            .enumerate()
            .filter(|(_, tpl)| !tpl.triggers.is_empty())
            .map(|(idx, tpl)| (idx as u32, tpl.triggers.as_slice()))
            .collect();
        if !trigger_overrides.is_empty() {
            payload.push(TRAILER_TAG_TEMPLATE_TRIGGERS);
            write_u32(&mut payload, trigger_overrides.len())?;
            for (idx, rules) in trigger_overrides {
                payload.extend_from_slice(&idx.to_le_bytes());
                write_u32(&mut payload, rules.len())?;
                for rule in rules {
                    match rule {
                        TriggerRule::WallReflect {
                            restitution,
                            max_bounces,
                        } => {
                            if !restitution.is_finite() || *restitution < 0.0 {
                                return Err(IrError::InvalidBytecode {
                                    reason: "WallReflect restitution must be finite and >= 0",
                                });
                            }
                            payload.push(0);
                            write_f64(&mut payload, *restitution);
                            payload.extend_from_slice(&max_bounces.to_le_bytes());
                        }
                        TriggerRule::Homing {
                            at_local_t,
                            target_tag,
                            speed,
                        } => {
                            if !at_local_t.is_finite()
                                || *at_local_t < 0.0
                                || !speed.is_finite()
                                || *speed <= 0.0
                            {
                                return Err(IrError::InvalidBytecode {
                                    reason: "Homing at_local_t must be >= 0 and speed > 0",
                                });
                            }
                            payload.push(1);
                            write_f64(&mut payload, *at_local_t);
                            write_string(&mut payload, target_tag)?;
                            write_f64(&mut payload, *speed);
                        }
                        TriggerRule::Proximity {
                            kind,
                            filter,
                            radius,
                            patch,
                        } => {
                            if !radius.is_finite() || *radius <= 0.0 {
                                return Err(IrError::InvalidBytecode {
                                    reason: "Proximity radius must be finite and > 0",
                                });
                            }
                            payload.push(2);
                            payload.push(*kind as u8);
                            write_u32(&mut payload, filter.include.len())?;
                            for tag in &filter.include {
                                write_string(&mut payload, tag)?;
                            }
                            write_u32(&mut payload, filter.exclude.len())?;
                            for tag in &filter.exclude {
                                write_string(&mut payload, tag)?;
                            }
                            write_f64(&mut payload, *radius);
                            encode_trigger_patch(&mut payload, patch)?;
                        }
                        TriggerRule::TimedPatch { at_local_t, patch } => {
                            if !at_local_t.is_finite() || *at_local_t <= 0.0 {
                                return Err(IrError::InvalidBytecode {
                                    reason: "TimedPatch at_local_t must be finite and > 0",
                                });
                            }
                            payload.push(3);
                            write_f64(&mut payload, *at_local_t);
                            encode_trigger_patch(&mut payload, patch)?;
                        }
                    }
                }
            }
        }

        let cycle_overrides: Vec<(u32, ColorCycle)> = self
            .templates
            .iter()
            .enumerate()
            .filter_map(|(idx, tpl)| tpl.color_cycle.map(|c| (idx as u32, c)))
            .collect();
        if !cycle_overrides.is_empty() {
            payload.push(TRAILER_TAG_TEMPLATE_COLOR_CYCLES);
            write_u32(&mut payload, cycle_overrides.len())?;
            for (idx, cycle) in cycle_overrides {
                payload.extend_from_slice(&idx.to_le_bytes());
                encode_color_cycle(&mut payload, &cycle)?;
            }
        }

        let payload_len = u32::try_from(payload.len()).map_err(|_| IrError::InvalidBytecode {
            reason: "encoded .kir payload exceeds u32::MAX bytes",
        })?;

        let mut out = Vec::with_capacity(KIR_HEADER_BYTES + payload.len());
        out.extend_from_slice(&KIR_MAGIC);
        out.extend_from_slice(&self.schema.major.to_le_bytes());
        out.extend_from_slice(&self.schema.minor.to_le_bytes());
        out.extend_from_slice(&self.schema.patch.to_le_bytes());
        out.extend_from_slice(&payload_len.to_le_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Parses and validates only the fixed `.kir` header and payload length framing.
    pub fn decode_header(bytes: &[u8]) -> Result<ProgramHeader, IrError> {
        if bytes.len() < KIR_HEADER_BYTES {
            return Err(IrError::InvalidBytecode {
                reason: "input shorter than 14-byte .kir header",
            });
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        validate_magic(magic)?;

        let major = u16::from_le_bytes([bytes[4], bytes[5]]);
        let minor = u16::from_le_bytes([bytes[6], bytes[7]]);
        let patch = u16::from_le_bytes([bytes[8], bytes[9]]);
        let bytecode_len = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);

        let expected_total = KIR_HEADER_BYTES
            .checked_add(bytecode_len as usize)
            .ok_or(IrError::InvalidBytecode {
                reason: "bytecode_len overflow",
            })?;
        if bytes.len() != expected_total {
            return Err(IrError::InvalidBytecode {
                reason: "input byte length does not match header bytecode_len",
            });
        }

        Ok(ProgramHeader::new(
            SchemaVersion::new(major, minor, patch),
            bytecode_len,
        ))
    }

    /// Atomically validates header schema compatibility and decodes a `.kir` binary payload.
    ///
    /// Incompatible major schema versions are rejected before reading any payload bytes.
    pub fn decode(bytes: &[u8], supported: SchemaVersion) -> Result<Self, IrError> {
        let header = Self::decode_header(bytes)?;
        header.validate_against(supported)?;

        let mut cursor = ByteCursor::new(&bytes[KIR_HEADER_BYTES..]);
        let template_count = cursor.read_u32()? as usize;
        let mut templates = Vec::with_capacity(template_count);
        for _ in 0..template_count {
            let trajectory = decode_trajectory(&mut cursor)?;
            let sdf_node = decode_sdf_node(&mut cursor)?;
            let sdf = sdf_node.validate()?;
            let bounding_radius = cursor.read_f64()?;
            if !bounding_radius.is_finite() || bounding_radius < 0.0 {
                return Err(IrError::InvalidGeometry {
                    primitive: "CurveTemplate",
                    reason: "bounding_radius must be finite and >= 0",
                });
            }
            let lifetime = cursor.read_f64()?;
            if lifetime.is_nan() || lifetime < 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "template lifetime must be non-NaN and >= 0",
                });
            }
            let color_rgba = [
                cursor.read_f32()?,
                cursor.read_f32()?,
                cursor.read_f32()?,
                cursor.read_f32()?,
            ];
            let emissive = cursor.read_f32()?;
            let atlas_id = cursor.read_u32()?;
            templates.push(CurveTemplate {
                trajectory,
                sdf,
                bounding_radius,
                lifetime,
                color_rgba,
                emissive,
                atlas_id,
                asset_symbol: None,
                attach_mode: AttachMode::Default,
                anchor_symbol: None,
                triggers: Vec::new(),
                color_cycle: None,
            });
        }

        let spawn_count = cursor.read_u32()? as usize;
        let mut spawns = Vec::with_capacity(spawn_count);
        for _ in 0..spawn_count {
            let template_id = cursor.read_u32()?;
            if (template_id as usize) >= templates.len() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded spawn template_id out of range",
                });
            }
            let t_birth = cursor.read_f64()?;
            let position_offset = cursor.read_vec3()?;
            let yaw_rad = cursor.read_f64()?;
            if !t_birth.is_finite() || !position_offset.is_finite() || !yaw_rad.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "spawn transform or birth time is non-finite",
                });
            }
            let collision_group = cursor.read_u32()?;
            let collision_mask = cursor.read_u32()?;
            spawns.push(SpawnInstance {
                template_id,
                t_birth,
                t_origin: None,
                position_offset,
                yaw_rad,
                collision_group,
                collision_mask,
            });
        }

        // Backward-compatible with v0.1.0 payloads that omit the manifest trailer.
        let manifest = if cursor.remaining() == 0 {
            BindingManifest::default()
        } else {
            decode_manifest(&mut cursor)?
        };

        // Optional backward-compatible tagged trailer blocks after the manifest.
        let mut seen_origin_trailer = false;
        let mut seen_asset_trailer = false;
        let mut seen_attach_trailer = false;
        let mut seen_trigger_trailer = false;
        let mut seen_cycle_trailer = false;
        while cursor.remaining() > 0 {
            match cursor.read_u8()? {
                TRAILER_TAG_SPAWN_ORIGIN_TIMES => {
                    if seen_origin_trailer {
                        return Err(IrError::InvalidBytecode {
                            reason: "duplicate origin timestamp trailer block",
                        });
                    }
                    seen_origin_trailer = true;
                    let override_count = cursor.read_u32()? as usize;
                    if override_count > spawns.len() {
                        return Err(IrError::InvalidBytecode {
                            reason: "origin timestamp override count exceeds spawn count",
                        });
                    }
                    for _ in 0..override_count {
                        let spawn_idx = cursor.read_u32()? as usize;
                        let t_origin = cursor.read_f64()?;
                        if spawn_idx >= spawns.len() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded origin timestamp override index out of range",
                            });
                        }
                        if !t_origin.is_finite() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded spawn t_origin is non-finite",
                            });
                        }
                        if spawns[spawn_idx].t_origin.is_some() {
                            return Err(IrError::InvalidBytecode {
                                reason: "duplicate origin timestamp override for spawn",
                            });
                        }
                        spawns[spawn_idx].t_origin = Some(t_origin);
                    }
                }
                TRAILER_TAG_TEMPLATE_ASSET_SYMBOLS => {
                    if seen_asset_trailer {
                        return Err(IrError::InvalidBytecode {
                            reason: "duplicate template asset symbol trailer block",
                        });
                    }
                    seen_asset_trailer = true;
                    let override_count = cursor.read_u32()? as usize;
                    if override_count > templates.len() {
                        return Err(IrError::InvalidBytecode {
                            reason: "template asset symbol count exceeds template count",
                        });
                    }
                    for _ in 0..override_count {
                        let tpl_idx = cursor.read_u32()? as usize;
                        let symbol = cursor.read_string()?;
                        if tpl_idx >= templates.len() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded template asset symbol index out of range",
                            });
                        }
                        if templates[tpl_idx].asset_symbol.is_some() {
                            return Err(IrError::InvalidBytecode {
                                reason: "duplicate template asset symbol override",
                            });
                        }
                        templates[tpl_idx].asset_symbol = Some(symbol);
                    }
                }
                TRAILER_TAG_TEMPLATE_ATTACH => {
                    if seen_attach_trailer {
                        return Err(IrError::InvalidBytecode {
                            reason: "duplicate template attach trailer block",
                        });
                    }
                    seen_attach_trailer = true;
                    let override_count = cursor.read_u32()? as usize;
                    if override_count > templates.len() {
                        return Err(IrError::InvalidBytecode {
                            reason: "template attach override count exceeds template count",
                        });
                    }
                    for _ in 0..override_count {
                        let tpl_idx = cursor.read_u32()? as usize;
                        let mode = AttachMode::from_tag(cursor.read_u8()?)?;
                        let has_symbol = cursor.read_u8()?;
                        let symbol = match has_symbol {
                            0 => None,
                            1 => Some(cursor.read_string()?),
                            _ => {
                                return Err(IrError::InvalidBytecode {
                                    reason: "invalid template anchor symbol presence flag",
                                });
                            }
                        };
                        if tpl_idx >= templates.len() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded template attach index out of range",
                            });
                        }
                        if templates[tpl_idx].attach_mode != AttachMode::Default
                            || templates[tpl_idx].anchor_symbol.is_some()
                        {
                            return Err(IrError::InvalidBytecode {
                                reason: "duplicate template attach override",
                            });
                        }
                        templates[tpl_idx].attach_mode = mode;
                        templates[tpl_idx].anchor_symbol = symbol;
                    }
                }
                TRAILER_TAG_TEMPLATE_TRIGGERS => {
                    if seen_trigger_trailer {
                        return Err(IrError::InvalidBytecode {
                            reason: "duplicate template trigger trailer block",
                        });
                    }
                    seen_trigger_trailer = true;
                    let override_count = cursor.read_u32()? as usize;
                    if override_count > templates.len() {
                        return Err(IrError::InvalidBytecode {
                            reason: "template trigger override count exceeds template count",
                        });
                    }
                    for _ in 0..override_count {
                        let tpl_idx = cursor.read_u32()? as usize;
                        if tpl_idx >= templates.len() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded template trigger index out of range",
                            });
                        }
                        if !templates[tpl_idx].triggers.is_empty() {
                            return Err(IrError::InvalidBytecode {
                                reason: "duplicate template trigger override",
                            });
                        }
                        let rule_count = cursor.read_u32()? as usize;
                        let mut rules = Vec::with_capacity(rule_count);
                        for _ in 0..rule_count {
                            match cursor.read_u8()? {
                                0 => {
                                    let restitution = cursor.read_f64()?;
                                    let max_bounces = cursor.read_u32()?;
                                    if !restitution.is_finite() || restitution < 0.0 {
                                        return Err(IrError::InvalidBytecode {
                                            reason: "decoded WallReflect restitution is invalid",
                                        });
                                    }
                                    rules.push(TriggerRule::WallReflect {
                                        restitution,
                                        max_bounces,
                                    });
                                }
                                1 => {
                                    let at_local_t = cursor.read_f64()?;
                                    let target_tag = cursor.read_string()?;
                                    let speed = cursor.read_f64()?;
                                    if !at_local_t.is_finite()
                                        || at_local_t < 0.0
                                        || !speed.is_finite()
                                        || speed <= 0.0
                                    {
                                        return Err(IrError::InvalidBytecode {
                                            reason: "decoded Homing parameters are invalid",
                                        });
                                    }
                                    rules.push(TriggerRule::Homing {
                                        at_local_t,
                                        target_tag,
                                        speed,
                                    });
                                }
                                2 => {
                                    let kind = ProximityKind::from_tag(cursor.read_u8()?)?;
                                    let inc_len = cursor.read_u32()? as usize;
                                    let mut include = Vec::with_capacity(inc_len);
                                    for _ in 0..inc_len {
                                        include.push(cursor.read_string()?);
                                    }
                                    let exc_len = cursor.read_u32()? as usize;
                                    let mut exclude = Vec::with_capacity(exc_len);
                                    for _ in 0..exc_len {
                                        exclude.push(cursor.read_string()?);
                                    }
                                    let radius = cursor.read_f64()?;
                                    if !radius.is_finite() || radius <= 0.0 {
                                        return Err(IrError::InvalidBytecode {
                                            reason: "decoded Proximity radius is invalid",
                                        });
                                    }
                                    let patch = decode_trigger_patch(&mut cursor)?;
                                    rules.push(TriggerRule::Proximity {
                                        kind,
                                        filter: TagFilter { include, exclude },
                                        radius,
                                        patch,
                                    });
                                }
                                3 => {
                                    let at_local_t = cursor.read_f64()?;
                                    if !at_local_t.is_finite() || at_local_t <= 0.0 {
                                        return Err(IrError::InvalidBytecode {
                                            reason: "decoded TimedPatch at_local_t is invalid",
                                        });
                                    }
                                    let patch = decode_trigger_patch(&mut cursor)?;
                                    rules.push(TriggerRule::TimedPatch { at_local_t, patch });
                                }
                                _ => {
                                    return Err(IrError::InvalidBytecode {
                                        reason: "unknown TriggerRule tag",
                                    });
                                }
                            }
                        }
                        templates[tpl_idx].triggers = rules;
                    }
                }
                TRAILER_TAG_TEMPLATE_COLOR_CYCLES => {
                    if seen_cycle_trailer {
                        return Err(IrError::InvalidBytecode {
                            reason: "duplicate template color cycle trailer block",
                        });
                    }
                    seen_cycle_trailer = true;
                    let override_count = cursor.read_u32()? as usize;
                    if override_count > templates.len() {
                        return Err(IrError::InvalidBytecode {
                            reason: "template color cycle count exceeds template count",
                        });
                    }
                    for _ in 0..override_count {
                        let tpl_idx = cursor.read_u32()? as usize;
                        let cycle = decode_color_cycle(&mut cursor)?;
                        if tpl_idx >= templates.len() {
                            return Err(IrError::InvalidBytecode {
                                reason: "decoded template color cycle index out of range",
                            });
                        }
                        if templates[tpl_idx].color_cycle.is_some() {
                            return Err(IrError::InvalidBytecode {
                                reason: "duplicate template color cycle override",
                            });
                        }
                        templates[tpl_idx].color_cycle = Some(cycle);
                    }
                }
                _ => {
                    return Err(IrError::InvalidBytecode {
                        reason: "unknown .kir trailer tag",
                    });
                }
            }
        }

        if cursor.remaining() != 0 {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected trailing bytes in .kir payload",
            });
        }

        Ok(Self {
            schema: header.schema,
            templates,
            spawns,
            manifest,
        })
    }
}

fn write_string(out: &mut Vec<u8>, value: &str) -> Result<(), IrError> {
    write_u32(out, value.len())?;
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

fn encode_color_cycle(out: &mut Vec<u8>, cycle: &ColorCycle) -> Result<(), IrError> {
    if !(2..=4).contains(&cycle.count) || !cycle.freq_hz.is_finite() || cycle.freq_hz <= 0.0 {
        return Err(IrError::InvalidBytecode {
            reason: "ColorCycle requires 2..=4 colors and finite freq_hz > 0",
        });
    }
    out.push(cycle.count);
    out.push(cycle.mode as u8);
    write_f32(out, cycle.freq_hz);
    for c in &cycle.colors[..cycle.count as usize] {
        for &ch in c {
            write_f32(out, ch);
        }
    }
    Ok(())
}

fn decode_color_cycle(cursor: &mut ByteCursor<'_>) -> Result<ColorCycle, IrError> {
    let count = cursor.read_u8()?;
    let mode = ColorCycleMode::from_tag(cursor.read_u8()?)?;
    let freq_hz = cursor.read_f32()?;
    if !(2..=4).contains(&count) || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err(IrError::InvalidBytecode {
            reason: "decoded ColorCycle has invalid count or freq_hz",
        });
    }
    let mut colors = [[1.0_f32; 4]; 4];
    for c in &mut colors[..count as usize] {
        *c = [
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
        ];
    }
    Ok(ColorCycle {
        colors,
        count,
        freq_hz,
        mode,
    })
}

fn encode_trigger_patch(out: &mut Vec<u8>, patch: &TriggerPatch) -> Result<(), IrError> {
    match patch.speed_scale {
        Some(scale) => {
            if !scale.is_finite() || scale < 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "TriggerPatch speed_scale must be finite and >= 0",
                });
            }
            out.push(1);
            write_f64(out, scale);
        }
        None => out.push(0),
    }
    match patch.angular_scale {
        Some(scale) => {
            if !scale.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "TriggerPatch angular_scale must be finite",
                });
            }
            out.push(1);
            write_f64(out, scale);
        }
        None => out.push(0),
    }
    match patch.angular_velocity_rad {
        Some(omega) => {
            if !omega.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "TriggerPatch angular_velocity_rad must be finite",
                });
            }
            out.push(1);
            write_f64(out, omega);
        }
        None => out.push(0),
    }
    match patch.acceleration {
        Some(acc) => {
            if !acc.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "TriggerPatch acceleration must be finite",
                });
            }
            out.push(1);
            write_vec3(out, acc);
        }
        None => out.push(0),
    }
    match patch.appearance {
        AppearancePatch::Keep => out.push(0),
        AppearancePatch::SetColor(c) => {
            out.push(1);
            for ch in c {
                write_f32(out, ch);
            }
        }
        AppearancePatch::SetCycle(cycle) => {
            out.push(2);
            encode_color_cycle(out, &cycle)?;
        }
        AppearancePatch::RestoreBase => out.push(3),
    }
    match patch.emissive {
        Some(em) => {
            out.push(1);
            write_f32(out, em);
        }
        None => out.push(0),
    }
    out.push(patch.lifecycle as u8);
    Ok(())
}

fn decode_trigger_patch(cursor: &mut ByteCursor<'_>) -> Result<TriggerPatch, IrError> {
    let speed_scale = match cursor.read_u8()? {
        0 => None,
        1 => {
            let s = cursor.read_f64()?;
            if !s.is_finite() || s < 0.0 {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded TriggerPatch speed_scale is invalid",
                });
            }
            Some(s)
        }
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch speed_scale flag",
            });
        }
    };
    let angular_scale = match cursor.read_u8()? {
        0 => None,
        1 => {
            let s = cursor.read_f64()?;
            if !s.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded TriggerPatch angular_scale is non-finite",
                });
            }
            Some(s)
        }
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch angular_scale flag",
            });
        }
    };
    let angular_velocity_rad = match cursor.read_u8()? {
        0 => None,
        1 => {
            let w = cursor.read_f64()?;
            if !w.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded TriggerPatch angular_velocity_rad is non-finite",
                });
            }
            Some(w)
        }
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch angular_velocity_rad flag",
            });
        }
    };
    let acceleration = match cursor.read_u8()? {
        0 => None,
        1 => {
            let a = cursor.read_vec3()?;
            if !a.is_finite() {
                return Err(IrError::InvalidBytecode {
                    reason: "decoded TriggerPatch acceleration is non-finite",
                });
            }
            Some(a)
        }
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch acceleration flag",
            });
        }
    };
    let appearance = match cursor.read_u8()? {
        0 => AppearancePatch::Keep,
        1 => AppearancePatch::SetColor([
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
            cursor.read_f32()?,
        ]),
        2 => AppearancePatch::SetCycle(decode_color_cycle(cursor)?),
        3 => AppearancePatch::RestoreBase,
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "unknown AppearancePatch tag",
            });
        }
    };
    let emissive = match cursor.read_u8()? {
        0 => None,
        1 => Some(cursor.read_f32()?),
        _ => {
            return Err(IrError::InvalidBytecode {
                reason: "invalid TriggerPatch emissive flag",
            });
        }
    };
    let lifecycle = LifecycleAction::from_tag(cursor.read_u8()?)?;
    Ok(TriggerPatch {
        speed_scale,
        angular_scale,
        angular_velocity_rad,
        acceleration,
        appearance,
        emissive,
        lifecycle,
    })
}

fn encode_manifest(out: &mut Vec<u8>, manifest: &BindingManifest) -> Result<(), IrError> {
    write_u32(out, manifest.bindings.len())?;
    for entry in &manifest.bindings {
        if !entry.required && entry.default_value.is_none() {
            return Err(IrError::InvalidBytecode {
                reason: "optional binding entry must declare an explicit deterministic default",
            });
        }
        out.push(entry.kind as u8);
        write_string(out, &entry.symbol)?;
        out.push(u8::from(entry.required));
        match entry.default_value {
            None => out.push(0),
            Some(val) => {
                if !val.is_finite() {
                    return Err(IrError::InvalidBytecode {
                        reason: "binding default value must be finite",
                    });
                }
                out.push(1);
                write_f64(out, val);
            }
        }
    }
    write_u32(out, manifest.required_tags.len())?;
    for tag in &manifest.required_tags {
        write_string(out, tag)?;
    }
    Ok(())
}

fn decode_manifest(cursor: &mut ByteCursor<'_>) -> Result<BindingManifest, IrError> {
    let binding_count = cursor.read_u32()? as usize;
    let mut bindings = Vec::with_capacity(binding_count);
    for _ in 0..binding_count {
        let kind = match cursor.read_u8()? {
            0 => BindingKind::Anchor,
            1 => BindingKind::Asset,
            2 => BindingKind::Material,
            3 => BindingKind::Parameter,
            _ => {
                return Err(IrError::InvalidBytecode {
                    reason: "unknown BindingKind opcode",
                });
            }
        };
        let symbol = cursor.read_string()?;
        let required = match cursor.read_u8()? {
            0 => false,
            1 => true,
            _ => {
                return Err(IrError::InvalidBytecode {
                    reason: "invalid BindingEntry required flag",
                });
            }
        };
        let default_value = match cursor.read_u8()? {
            0 => None,
            1 => {
                let v = cursor.read_f64()?;
                if !v.is_finite() {
                    return Err(IrError::InvalidBytecode {
                        reason: "decoded binding default value is non-finite",
                    });
                }
                Some(v)
            }
            _ => {
                return Err(IrError::InvalidBytecode {
                    reason: "invalid BindingEntry default tag",
                });
            }
        };
        if !required && default_value.is_none() {
            return Err(IrError::InvalidBytecode {
                reason: "decoded optional binding is missing an explicit default",
            });
        }
        bindings.push(BindingEntry {
            kind,
            symbol,
            required,
            default_value,
        });
    }

    let tag_count = cursor.read_u32()? as usize;
    let mut required_tags = Vec::with_capacity(tag_count);
    for _ in 0..tag_count {
        required_tags.push(cursor.read_string()?);
    }

    Ok(BindingManifest {
        bindings,
        required_tags,
    })
}

fn write_u32(out: &mut Vec<u8>, value: usize) -> Result<(), IrError> {
    let raw = u32::try_from(value).map_err(|_| IrError::InvalidBytecode {
        reason: "collection count exceeds u32::MAX",
    })?;
    out.extend_from_slice(&raw.to_le_bytes());
    Ok(())
}

fn write_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}

fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}

fn write_vec3(out: &mut Vec<u8>, v: Vec3) {
    write_f64(out, v.x);
    write_f64(out, v.y);
    write_f64(out, v.z);
}

fn encode_trajectory(out: &mut Vec<u8>, traj: &TrajectoryPrimitive) {
    match *traj {
        TrajectoryPrimitive::Static { origin } => {
            out.push(0);
            write_vec3(out, origin);
        }
        TrajectoryPrimitive::Linear { origin, velocity } => {
            out.push(1);
            write_vec3(out, origin);
            write_vec3(out, velocity);
        }
        TrajectoryPrimitive::ConstantAcceleration {
            origin,
            velocity,
            acceleration,
        } => {
            out.push(2);
            write_vec3(out, origin);
            write_vec3(out, velocity);
            write_vec3(out, acceleration);
        }
        TrajectoryPrimitive::CircularArc {
            center,
            radius,
            initial_angle,
            angular_velocity,
            axial_velocity,
        } => {
            out.push(3);
            write_vec3(out, center);
            write_f64(out, radius);
            write_f64(out, initial_angle);
            write_f64(out, angular_velocity);
            write_f64(out, axial_velocity);
        }
        TrajectoryPrimitive::CubicHermite {
            p0,
            v0,
            p1,
            v1,
            duration,
        } => {
            out.push(4);
            write_vec3(out, p0);
            write_vec3(out, v0);
            write_vec3(out, p1);
            write_vec3(out, v1);
            write_f64(out, duration);
        }
    }
}

fn encode_sdf_node(out: &mut Vec<u8>, node: &SdfNode) {
    match node {
        SdfNode::Primitive(SdfPrimitive::Sphere { center, radius }) => {
            out.push(0);
            write_vec3(out, *center);
            write_f64(out, *radius);
        }
        SdfNode::Primitive(SdfPrimitive::Capsule { start, end, radius }) => {
            out.push(1);
            write_vec3(out, *start);
            write_vec3(out, *end);
            write_f64(out, *radius);
        }
        SdfNode::Union { a, b } => {
            out.push(2);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
        }
        SdfNode::Intersection { a, b } => {
            out.push(3);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
        }
        SdfNode::SmoothUnion { a, b, k } => {
            out.push(4);
            encode_sdf_node(out, a);
            encode_sdf_node(out, b);
            write_f64(out, *k);
        }
        SdfNode::Translate { child, offset } => {
            out.push(5);
            encode_sdf_node(out, child);
            write_vec3(out, *offset);
        }
        SdfNode::UniformScale { child, factor } => {
            out.push(6);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::DomainScale { child, factor } => {
            out.push(7);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::OutputScale { child, factor } => {
            out.push(8);
            encode_sdf_node(out, child);
            write_f64(out, *factor);
        }
        SdfNode::OpaqueWarp {
            child,
            explicit_bound,
        } => {
            out.push(9);
            encode_sdf_node(out, child);
            match explicit_bound {
                None => out.push(0),
                Some(bound) => {
                    out.push(1);
                    write_f64(out, bound.value());
                }
            }
        }
    }
}

struct ByteCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], IrError> {
        let end = self.pos.checked_add(N).ok_or(IrError::InvalidBytecode {
            reason: "cursor overflow",
        })?;
        if end > self.data.len() {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected end of .kir payload",
            });
        }
        let mut buf = [0u8; N];
        buf.copy_from_slice(&self.data[self.pos..end]);
        self.pos = end;
        Ok(buf)
    }

    fn read_u8(&mut self) -> Result<u8, IrError> {
        Ok(self.read_bytes::<1>()?[0])
    }

    fn read_u32(&mut self) -> Result<u32, IrError> {
        Ok(u32::from_le_bytes(self.read_bytes::<4>()?))
    }

    fn read_f32(&mut self) -> Result<f32, IrError> {
        Ok(f32::from_bits(u32::from_le_bytes(self.read_bytes::<4>()?)))
    }

    fn read_f64(&mut self) -> Result<f64, IrError> {
        Ok(f64::from_bits(u64::from_le_bytes(self.read_bytes::<8>()?)))
    }

    fn read_vec3(&mut self) -> Result<Vec3, IrError> {
        Ok(Vec3::new(
            self.read_f64()?,
            self.read_f64()?,
            self.read_f64()?,
        ))
    }

    fn read_string(&mut self) -> Result<String, IrError> {
        let len = self.read_u32()? as usize;
        let end = self.pos.checked_add(len).ok_or(IrError::InvalidBytecode {
            reason: "string length overflow",
        })?;
        if end > self.data.len() {
            return Err(IrError::InvalidBytecode {
                reason: "unexpected end of .kir payload while reading string",
            });
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        let s = core::str::from_utf8(slice).map_err(|_| IrError::InvalidBytecode {
            reason: "invalid UTF-8 string in .kir manifest",
        })?;
        Ok(s.to_string())
    }
}

fn decode_trajectory(cursor: &mut ByteCursor<'_>) -> Result<TrajectoryPrimitive, IrError> {
    match cursor.read_u8()? {
        0 => TrajectoryPrimitive::static_at(cursor.read_vec3()?),
        1 => TrajectoryPrimitive::linear(cursor.read_vec3()?, cursor.read_vec3()?),
        2 => TrajectoryPrimitive::constant_acceleration(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
        ),
        3 => TrajectoryPrimitive::circular_arc(
            cursor.read_vec3()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
            cursor.read_f64()?,
        ),
        4 => TrajectoryPrimitive::cubic_hermite(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_f64()?,
        ),
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown TrajectoryPrimitive opcode",
        }),
    }
}

fn decode_sdf_node(cursor: &mut ByteCursor<'_>) -> Result<SdfNode, IrError> {
    match cursor.read_u8()? {
        0 => Ok(SdfNode::Primitive(SdfPrimitive::sphere(
            cursor.read_vec3()?,
            cursor.read_f64()?,
        )?)),
        1 => Ok(SdfNode::Primitive(SdfPrimitive::capsule(
            cursor.read_vec3()?,
            cursor.read_vec3()?,
            cursor.read_f64()?,
        )?)),
        2 => Ok(SdfNode::Union {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
        }),
        3 => Ok(SdfNode::Intersection {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
        }),
        4 => Ok(SdfNode::SmoothUnion {
            a: Box::new(decode_sdf_node(cursor)?),
            b: Box::new(decode_sdf_node(cursor)?),
            k: cursor.read_f64()?,
        }),
        5 => Ok(SdfNode::Translate {
            child: Box::new(decode_sdf_node(cursor)?),
            offset: cursor.read_vec3()?,
        }),
        6 => Ok(SdfNode::UniformScale {
            child: Box::new(decode_sdf_node(cursor)?),
            factor: cursor.read_f64()?,
        }),
        7 => Ok(SdfNode::DomainScale {
            child: Box::new(decode_sdf_node(cursor)?),
            factor: cursor.read_f64()?,
        }),
        8 => Ok(SdfNode::OutputScale {
            child: Box::new(decode_sdf_node(cursor)?),
            factor: cursor.read_f64()?,
        }),
        9 => {
            let child = Box::new(decode_sdf_node(cursor)?);
            let has_bound = cursor.read_u8()?;
            let explicit_bound = match has_bound {
                0 => None,
                1 => Some(LipschitzBound::new(cursor.read_f64()?)?),
                _ => {
                    return Err(IrError::InvalidBytecode {
                        reason: "invalid OpaqueWarp explicit_bound tag",
                    });
                }
            };
            Ok(SdfNode::OpaqueWarp {
                child,
                explicit_bound,
            })
        }
        _ => Err(IrError::InvalidBytecode {
            reason: "unknown SdfNode opcode",
        }),
    }
}
