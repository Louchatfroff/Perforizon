use super::{Colour, Opt, step};
use crate::particles::tuning::{Tune, Tuning};
use horizon_hooks::look::{Border, Look, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Switch,
    Colour,
    Number {
        lo: i16,
        hi: i16,
        by: i16,
        at: i16,
        div: i16,
        unit: &'static str,
    },
    Choice(&'static [(&'static str, &'static str)]),
}
impl Kind {
    const fn start(self) -> i16 {
        match self {
            Kind::Switch | Kind::Colour | Kind::Choice(_) => 0,
            Kind::Number { at, .. } => at,
        }
    }

    pub(super) fn read(self, value: &str) -> Option<i16> {
        match (self, value) {
            (Kind::Switch, "true") => Some(1),
            (Kind::Switch, "false") | (Kind::Colour, "off") => Some(0),
            (Kind::Switch, _) => None,
            (Kind::Colour, v) => Colour::ALL[1..]
                .iter()
                .position(|c| c.name() == v)
                .map(|i| i as i16 + 1),
            (Kind::Choice(all), v) => all.iter().position(|(n, _)| *n == v).map(|i| i as i16),
            (Kind::Number { lo, hi, .. }, v) => v.parse::<i16>().ok().map(|v| v.clamp(lo, hi)),
        }
    }

    pub(super) fn write(self, v: i16) -> String {
        match self {
            Kind::Switch => (v != 0).to_string(),
            Kind::Colour => colour(v).map_or("off", Colour::name).to_owned(),
            Kind::Choice(all) => all[v as usize].0.to_owned(),
            Kind::Number { .. } => v.to_string(),
        }
    }

    pub(super) fn text(self, v: i16) -> Option<String> {
        match self {
            Kind::Switch => None,
            Kind::Colour => {
                Some(colour(v).map_or_else(|| crate::lang::get_or("Off", "Off"), Colour::label))
            }
            Kind::Choice(all) => {
                let (name, english) = all[v as usize];
                Some(crate::lang::get_or(
                    &format!("horizon.pvp.choice.{name}"),
                    english,
                ))
            }
            Kind::Number { div: 1, unit, .. } => Some(format!("{v}{unit}")),
            Kind::Number { div, unit, .. } => {
                let digits = if div == 10 { 1 } else { 2 };
                Some(format!("{:.digits$}{unit}", f32::from(v) / f32::from(div)))
            }
        }
    }

    pub(super) fn step(self, v: i16, back: bool) -> i16 {
        match self {
            Kind::Switch => i16::from(v == 0),
            Kind::Colour => {
                let all: [i16; Colour::ALL.len()] = std::array::from_fn(|i| i as i16);
                step(&all, v, back)
            }
            Kind::Choice(all) => {
                let n = all.len() as i16;
                (v + if back { n - 1 } else { 1 }) % n
            }
            Kind::Number { lo, hi, by, .. } => match back {
                false if v >= hi => lo,
                false => (v + by).min(hi),
                true if v <= lo => hi,
                true => (v - by).max(lo),
            },
        }
    }
}
const fn number(lo: i16, hi: i16, by: i16, at: i16, unit: &'static str) -> Kind {
    Kind::Number {
        lo,
        hi,
        by,
        at,
        div: 1,
        unit,
    }
}
const fn tenths(lo: i16, hi: i16, by: i16, at: i16, unit: &'static str) -> Kind {
    Kind::Number {
        lo,
        hi,
        by,
        at,
        div: 10,
        unit,
    }
}
const fn hundredths(lo: i16, hi: i16, by: i16) -> Kind {
    Kind::Number {
        lo,
        hi,
        by,
        at: 0,
        div: 100,
        unit: "",
    }
}
pub(super) const fn percent(lo: i16, hi: i16, by: i16) -> Kind {
    number(lo, hi, by, 100, "%")
}
const HIT_EFFECTS: &[(&str, &str)] = &[
    ("every_hit", "Every hit"),
    ("hurt_before", "Things hurt before"),
    ("real_damage", "Real damage"),
];
const RUNNERS: &[(&str, &str)] = &[
    ("runners_all", "All"),
    ("runners_visible", "Visible ones only"),
];
const THIRD_PLACES: &[(&str, &str)] = &[
    ("off", "Off"),
    ("old_tools", "Blocks, bows and tools"),
    ("old_all", "All items"),
];
const RODS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("rod_1_7", "1.7"),
    ("rod_1_8", "1.8"),
    ("rod_1_13", "1.13"),
];
const EQUIPS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("equip_1_7", "1.7"),
    ("equip_1_8", "1.8"),
    ("equip_none", "No animation"),
];
const DROPS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("drops_face", "Face the camera"),
    ("drops_flat", "Flat, face the camera"),
];
const F3_CROSSHAIRS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("f3_1_7", "1.7: normal crosshair"),
    ("f3_1_8", "1.8: axes of one size"),
];
const TABS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("tab_1_7", "1.7"),
    ("tab_no_heads", "No heads"),
];
const EFFECTS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("effects_1_8", "1.8: left of the inventory"),
    ("effects_wide", "1.21.10: full width"),
];
const SNEAKS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("sneak_1_7", "1.7: down at once, slow rise"),
    ("sneak_1_8", "1.8: down and up at once"),
];
const HURT_STYLES: &[(&str, &str)] = &[
    ("off", "Off"),
    ("hurt_1_7", "1.7: strong"),
    ("hurt_1_8", "1.8: light"),
];
const VOID_FOGS: &[(&str, &str)] = &[
    ("off", "Off"),
    ("void_fog", "Fog"),
    ("void_dust", "Particles"),
    ("void_both", "Fog and particles"),
];
const TURNED: &[(&str, &str)] = &[
    ("off", "Off"),
    ("turned_players", "Players"),
    ("turned_all", "Players and mobs"),
];

macro_rules! ported {
    ($($field:ident, $opt:ident, $key:literal, $kind:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Ported { $(pub $field: i16),* }
        const TABLE: &[(Opt, &str, Kind)] = &[$((Opt::$opt, $key, $kind)),*];
        const VANILLA: Ported = Ported { $($field: $kind.start()),* };
        impl Ported {
            pub(super) fn slot(&mut self, opt: Opt) -> Option<&mut i16> {
                Some(match opt {
                    $(Opt::$opt => &mut self.$field,)*
                    _ => return None,
                })
            }
        }
        pub(super) fn kind(opt: Opt) -> Option<Kind> {
            Some(match opt {
                $(Opt::$opt => $kind,)*
                _ => return None,
            })
        }
    };
}
ported! {
    hide_lightning, HideLightning, "hideLightning", Kind::Switch;
    lightning_colour, LightningColour, "lightningColour", Kind::Colour;
    hide_fishing_line, HideFishingLine, "hideFishingLine", Kind::Switch;
    fishing_line_colour, FishingLineColour, "fishingLineColour", Kind::Colour;
    fishing_line_width, FishingLineWidth, "fishingLineWidth", percent(10, 500, 10);
    hide_bobber, HideBobber, "hideBobber", Kind::Switch;
    bobber_colour, BobberColour, "bobberColour", Kind::Colour;
    hide_hooked_bobber, HideHookedBobber, "hideHookedBobber", Kind::Switch;
    border_still_colour, BorderStillColour, "borderStillColour", Kind::Colour;
    border_still_opacity, BorderStillOpacity, "borderStillOpacity", percent(0, 100, 10);
    border_growing_colour, BorderGrowingColour, "borderGrowingColour", Kind::Colour;
    border_growing_opacity, BorderGrowingOpacity, "borderGrowingOpacity", percent(0, 100, 10);
    border_shrinking_colour, BorderShrinkingColour, "borderShrinkingColour", Kind::Colour;
    border_shrinking_opacity, BorderShrinkingOpacity, "borderShrinkingOpacity", percent(0, 100, 10);
    fire_height, FireHeight, "fireHeight", percent(0, 100, 5);
    no_shading, NoShading, "noShading", Kind::Switch;
    hide_plants, HidePlants, "hidePlants", Kind::Switch;
    particle_shield, ParticleShield, "particleShield", tenths(0, 50, 2, 0, "");
    particle_bright, ParticleBright, "particleBright", Kind::Switch;
    particle_replace_colour, ParticleReplaceColour, "particleReplaceColour", Kind::Switch;
    hide_own_potions, HideOwnPotions, "hideOwnPotions", Kind::Switch;
    hide_running_particles, HideRunningParticles, "hideRunningParticles", Kind::Switch;
    running_particles_of, RunningParticlesOf, "runningParticlesOf", Kind::Choice(RUNNERS);
    hide_landing_particles, HideLandingParticles, "hideLandingParticles", Kind::Switch;
    always_critical, AlwaysCritical, "alwaysCritical", Kind::Switch;
    always_enchanted, AlwaysEnchanted, "alwaysEnchanted", Kind::Switch;
    hit_effects_on, HitEffectsOn, "hitEffectsOn", Kind::Choice(HIT_EFFECTS);
    hits_amount, HitsAmount, "hitsParticleAmount", percent(0, 100, 10);
    hits_size, HitsSize, "hitsParticleSize", percent(50, 500, 25);
    hits_colour, HitsColour, "hitsParticleColour", Kind::Colour;
    hits_fade, HitsFade, "hitsParticleFade", percent(0, 100, 10);
    potions_amount, PotionsAmount, "potionsParticleAmount", percent(0, 100, 10);
    potions_size, PotionsSize, "potionsParticleSize", percent(50, 500, 25);
    potions_colour, PotionsColour, "potionsParticleColour", Kind::Colour;
    potions_fade, PotionsFade, "potionsParticleFade", percent(0, 100, 10);
    explosions_amount, ExplosionsAmount, "explosionsParticleAmount", percent(0, 100, 10);
    explosions_size, ExplosionsSize, "explosionsParticleSize", percent(50, 500, 25);
    explosions_colour, ExplosionsColour, "explosionsParticleColour", Kind::Colour;
    explosions_fade, ExplosionsFade, "explosionsParticleFade", percent(0, 100, 10);
    smoke_amount, SmokeAmount, "smokeParticleAmount", percent(0, 100, 10);
    smoke_size, SmokeSize, "smokeParticleSize", percent(50, 500, 25);
    smoke_colour, SmokeColour, "smokeParticleColour", Kind::Colour;
    smoke_fade, SmokeFade, "smokeParticleFade", percent(0, 100, 10);
    blocks_amount, BlocksAmount, "blocksParticleAmount", percent(0, 100, 10);
    blocks_size, BlocksSize, "blocksParticleSize", percent(50, 100, 25);
    blocks_colour, BlocksColour, "blocksParticleColour", Kind::Colour;
    blocks_fade, BlocksFade, "blocksParticleFade", percent(0, 100, 10);
    other_amount, OtherAmount, "otherParticleAmount", percent(0, 100, 10);
    other_size, OtherSize, "otherParticleSize", percent(50, 500, 25);
    other_colour, OtherColour, "otherParticleColour", Kind::Colour;
    other_fade, OtherFade, "otherParticleFade", percent(0, 100, 10);
    held_size, HeldSize, "heldSize", percent(25, 200, 5);
    held_side, HeldSide, "heldSide", hundredths(-50, 50, 5);
    held_height, HeldHeight, "heldHeight", hundredths(-50, 50, 5);
    held_depth, HeldDepth, "heldDepth", hundredths(-50, 50, 5);
    held_pitch, HeldPitch, "heldPitch", number(-180, 180, 5, 0, "°");
    held_yaw, HeldYaw, "heldYaw", number(-180, 180, 5, 0, "°");
    held_roll, HeldRoll, "heldRoll", number(-180, 180, 5, 0, "°");
    swing_speed, SwingSpeed, "swingSpeed", percent(25, 400, 25);
    swing_ignores_haste, SwingIgnoresHaste, "swingIgnoresHaste", Kind::Switch;
    swing_ignores_fatigue, SwingIgnoresFatigue, "swingIgnoresFatigue", Kind::Switch;
    swing_stays, SwingStays, "swingStays", Kind::Switch;
    swing_keeps_angle, SwingKeepsAngle, "swingKeepsAngle", Kind::Switch;
    hand_stays, HandStays, "handStays", Kind::Switch;
    use_swing, UseSwing, "useSwing", Kind::Switch;
    miss_swing, MissSwing, "missSwing", Kind::Switch;
    red_armour, RedArmour, "redArmour", Kind::Switch;
    hearts_blink_hurt, HeartsBlinkHurt, "heartsBlinkHurt", Kind::Switch;
    outline_always, OutlineAlways, "outlineAlways", Kind::Switch;
    backwards_walk, BackwardsWalk, "backwardsWalk", Kind::Switch;
    old_block_arm, OldBlockArm, "oldBlockArm", Kind::Switch;
    steady_bow_arms, SteadyBowArms, "steadyBowArms", Kind::Switch;
    old_item_place, OldItemPlace, "oldItemPlace", Kind::Switch;
    lunar_items, LunarItems, "lunarItems", Kind::Switch;
    lunar_block, LunarBlock, "lunarBlock", Kind::Switch;
    old_thin_blocks, OldThinBlocks, "oldThinBlocks", Kind::Switch;
    old_heads, OldHeads, "oldHeads", Kind::Switch;
    rod_version, RodVersion, "rodVersion", Kind::Choice(RODS);
    old_third_place, OldThirdPlace, "oldThirdPlace", Kind::Choice(THIRD_PLACES);
    old_mob_place, OldMobPlace, "oldMobPlace", Kind::Switch;
    sword_block_side, SwordBlockSide, "swordBlockSide", hundredths(-100, 100, 5);
    sword_block_height, SwordBlockHeight, "swordBlockHeight", hundredths(-100, 100, 5);
    sword_block_depth, SwordBlockDepth, "swordBlockDepth", hundredths(-100, 100, 5);
    sword_block_pitch, SwordBlockPitch, "swordBlockPitch", number(-180, 180, 5, 0, "°");
    sword_block_yaw, SwordBlockYaw, "swordBlockYaw", number(-180, 180, 5, 0, "°");
    sword_block_roll, SwordBlockRoll, "swordBlockRoll", number(-180, 180, 5, 0, "°");
    sword_block_size, SwordBlockSize, "swordBlockSize", percent(25, 200, 5);
    eat_side, EatSide, "eatSide", hundredths(-100, 100, 5);
    eat_height, EatHeight, "eatHeight", hundredths(-100, 100, 5);
    eat_depth, EatDepth, "eatDepth", hundredths(-100, 100, 5);
    eat_pitch, EatPitch, "eatPitch", number(-180, 180, 5, 0, "°");
    eat_yaw, EatYaw, "eatYaw", number(-180, 180, 5, 0, "°");
    eat_roll, EatRoll, "eatRoll", number(-180, 180, 5, 0, "°");
    eat_size, EatSize, "eatSize", percent(25, 200, 5);
    eat_bob, EatBob, "eatBob", percent(0, 300, 10);
    eat_speed, EatSpeed, "eatSpeed", percent(25, 300, 25);
    eat_beside, EatBeside, "eatBeside", Kind::Switch;
    swing_side, SwingSide, "swingSide", percent(0, 200, 10);
    swing_height, SwingHeight, "swingHeight", percent(0, 200, 10);
    swing_depth, SwingDepth, "swingDepth", percent(0, 200, 10);
    hand_follows, HandFollows, "handFollows", Kind::Switch;
    equip_version, EquipVersion, "equipVersion", Kind::Choice(EQUIPS);
    equip_speed, EquipSpeed, "equipSpeed", percent(25, 250, 25);
    equip_full, EquipFull, "equipFull", Kind::Switch;
    old_use_dip, OldUseDip, "oldUseDip", Kind::Switch;
    boat_items, BoatItems, "boatItems", Kind::Switch;
    always_use_swing, AlwaysUseSwing, "alwaysUseSwing", Kind::Switch;
    off_hand_use_swing, OffHandUseSwing, "offHandUseSwing", Kind::Switch;
    hide_throw_swing, HideThrowSwing, "hideThrowSwing", Kind::Switch;
    hide_entity_swing, HideEntitySwing, "hideEntitySwing", Kind::Switch;
    one_use, OneUse, "oneUse", Kind::Switch;
    drops, Drops, "drops", Kind::Choice(DROPS);
    drops_tilt, DropsTilt, "dropsTilt", Kind::Switch;
    flat_frames, FlatFrames, "flatFrames", Kind::Switch;
    flat_no_glint, FlatNoGlint, "flatNoGlint", Kind::Switch;
    dropped_side, DroppedSide, "droppedSide", hundredths(-100, 100, 5);
    dropped_height, DroppedHeight, "droppedHeight", hundredths(-100, 100, 5);
    dropped_depth, DroppedDepth, "droppedDepth", hundredths(-100, 100, 5);
    dropped_pitch, DroppedPitch, "droppedPitch", number(-180, 180, 5, 0, "°");
    dropped_yaw, DroppedYaw, "droppedYaw", number(-180, 180, 5, 0, "°");
    dropped_roll, DroppedRoll, "droppedRoll", number(-180, 180, 5, 0, "°");
    dropped_size, DroppedSize, "droppedSize", percent(25, 200, 5);
    thrown_side, ThrownSide, "thrownSide", hundredths(-100, 100, 5);
    thrown_height, ThrownHeight, "thrownHeight", hundredths(-100, 100, 5);
    thrown_depth, ThrownDepth, "thrownDepth", hundredths(-100, 100, 5);
    thrown_pitch, ThrownPitch, "thrownPitch", number(-180, 180, 5, 0, "°");
    thrown_yaw, ThrownYaw, "thrownYaw", number(-180, 180, 5, 0, "°");
    thrown_roll, ThrownRoll, "thrownRoll", number(-180, 180, 5, 0, "°");
    thrown_size, ThrownSize, "thrownSize", percent(25, 200, 5);
    fireball_side, FireballSide, "fireballSide", hundredths(-100, 100, 5);
    fireball_height, FireballHeight, "fireballHeight", hundredths(-100, 100, 5);
    fireball_depth, FireballDepth, "fireballDepth", hundredths(-100, 100, 5);
    fireball_pitch, FireballPitch, "fireballPitch", number(-180, 180, 5, 0, "°");
    fireball_yaw, FireballYaw, "fireballYaw", number(-180, 180, 5, 0, "°");
    fireball_roll, FireballRoll, "fireballRoll", number(-180, 180, 5, 0, "°");
    fireball_size, FireballSize, "fireballSize", percent(25, 200, 5);
    thrown_early, ThrownEarly, "thrownEarly", Kind::Switch;
    egg_snow, EggSnow, "eggSnow", Kind::Switch;
    pickup_feet, PickupFeet, "pickupFeet", Kind::Switch;
    pickup_height, PickupHeight, "pickupHeight", hundredths(-100, 100, 5);
    no_pickup, NoPickup, "noPickup", Kind::Switch;
    old_item_glint, OldItemGlint, "oldItemGlint", Kind::Switch;
    full_glint, FullGlint, "fullGlint", Kind::Switch;
    potion_glint, PotionGlint, "potionGlint", Kind::Switch;
    old_durability, OldDurability, "oldDurability", Kind::Switch;
    old_rarity, OldRarity, "oldRarity", Kind::Switch;
    third_crosshair, ThirdCrosshair, "thirdCrosshair", Kind::Switch;
    crosshair_shift, CrosshairShift, "crosshairShift", Kind::Switch;
    f3_crosshair, F3Crosshair, "f3Crosshair", Kind::Choice(F3_CROSSHAIRS);
    f3_no_back, F3NoBack, "f3NoBack", Kind::Switch;
    f3_shadow, F3Shadow, "f3Shadow", Kind::Switch;
    old_tab, OldTab, "oldTab", Kind::Choice(TABS);
    old_effects, OldEffects, "oldEffects", Kind::Choice(EFFECTS);
    old_tooltip, OldTooltip, "oldTooltip", Kind::Switch;
    old_slot_hover, OldSlotHover, "oldSlotHover", Kind::Switch;
    old_button_text, OldButtonText, "oldButtonText", Kind::Switch;
    list_edges, ListEdges, "listEdges", Kind::Switch;
    old_chat_place, OldChatPlace, "oldChatPlace", Kind::Switch;
    sneak_version, SneakVersion, "sneakVersion", Kind::Choice(SNEAKS);
    long_rise, LongRise, "longRise", Kind::Switch;
    sneak_feet, SneakFeet, "sneakFeet", Kind::Switch;
    fall_tilt, FallTilt, "fallTilt", Kind::Switch;
    hurt_tilt, HurtTilt, "hurtTilt", Kind::Switch;
    late_hurt_tilt, LateHurtTilt, "lateHurtTilt", Kind::Switch;
    head_snap, HeadSnap, "headSnap", Kind::Switch;
    dead_limbs, DeadLimbs, "deadLimbs", Kind::Switch;
    thin_arm_place, ThinArmPlace, "thinArmPlace", Kind::Switch;
    locked_block_arm, LockedBlockArm, "lockedBlockArm", Kind::Switch;
    wavy_arms, WavyArms, "wavyArms", Kind::Switch;
    mirror_swing, MirrorSwing, "mirrorSwing", Kind::Switch;
    old_cape, OldCape, "oldCape", Kind::Switch;
    cape_free_lean, CapeFreeLean, "capeFreeLean", Kind::Switch;
    cape_no_swing, CapeNoSwing, "capeNoSwing", Kind::Switch;
    cape_on_back, CapeOnBack, "capeOnBack", Kind::Switch;
    cape_sneak, CapeSneak, "capeSneak", Kind::Switch;
    red_cape, RedCape, "redCape", Kind::Switch;
    red_hand, RedHand, "redHand", Kind::Switch;
    hurt_style, HurtStyle, "hurtStyle", Kind::Choice(HURT_STYLES);
    void_fog, VoidFog, "voidFog", Kind::Choice(VOID_FOGS);
    old_void_level, OldVoidLevel, "oldVoidLevel", Kind::Switch;
    dark_fog, DarkFog, "darkFog", Kind::Switch;
    old_water_fog, OldWaterFog, "oldWaterFog", Kind::Switch;
    old_water_overlay, OldWaterOverlay, "oldWaterOverlay", Kind::Switch;
    blue_void, BlueVoid, "blueVoid", Kind::Switch;
    planar_sky, PlanarSky, "planarSky", Kind::Switch;
    near_sky, NearSky, "nearSky", Kind::Switch;
    low_clouds, LowClouds, "lowClouds", Kind::Switch;
    near_clouds, NearClouds, "nearClouds", Kind::Switch;
    old_light_sides, OldLightSides, "oldLightSides", Kind::Switch;
    old_flames, OldFlames, "oldFlames", Kind::Switch;
    high_flames, HighFlames, "highFlames", Kind::Switch;
    hide_sleeper, HideSleeper, "hideSleeper", Kind::Switch;
    upside_down, UpsideDown, "upsideDown", Kind::Choice(TURNED);
    old_cracks, OldCracks, "oldCracks", Kind::Switch;
    smooth_particles, SmoothParticles, "smoothParticles", Kind::Switch;
    blend_potions, BlendPotions, "blendPotions", Kind::Switch;
    high_strike, HighStrike, "highStrike", Kind::Switch;
    quiet_indicator, QuietIndicator, "quietIndicator", Kind::Switch;
    old_splash, OldSplash, "oldSplash", Kind::Switch;
    title_after_server, TitleAfterServer, "titleAfterServer", Kind::Switch;
    server_bobber, ServerBobber, "serverBobber", Kind::Switch;
}
impl Default for Ported {
    fn default() -> Self {
        VANILLA
    }
}

pub(super) const ROWS: &[(&str, &[Opt])] = &[
    (
        "horizon.pvp.header.world",
        &[
            Opt::HideLightning,
            Opt::LightningColour,
            Opt::HideFishingLine,
            Opt::FishingLineColour,
            Opt::FishingLineWidth,
            Opt::HideBobber,
            Opt::BobberColour,
            Opt::HideHookedBobber,
            Opt::BorderStillColour,
            Opt::BorderStillOpacity,
            Opt::BorderGrowingColour,
            Opt::BorderGrowingOpacity,
            Opt::BorderShrinkingColour,
            Opt::BorderShrinkingOpacity,
            Opt::FireHeight,
            Opt::NoShading,
            Opt::HidePlants,
        ],
    ),
    (
        "horizon.pvp.header.particles",
        &[
            Opt::ParticleShield,
            Opt::ParticleBright,
            Opt::ParticleReplaceColour,
            Opt::HideOwnPotions,
            Opt::HideRunningParticles,
            Opt::HideLandingParticles,
            Opt::RunningParticlesOf,
            Opt::AlwaysCritical,
            Opt::AlwaysEnchanted,
            Opt::HitEffectsOn,
            Opt::HitsAmount,
            Opt::HitsSize,
            Opt::HitsColour,
            Opt::HitsFade,
            Opt::PotionsAmount,
            Opt::PotionsSize,
            Opt::PotionsColour,
            Opt::PotionsFade,
            Opt::ExplosionsAmount,
            Opt::ExplosionsSize,
            Opt::ExplosionsColour,
            Opt::ExplosionsFade,
            Opt::SmokeAmount,
            Opt::SmokeSize,
            Opt::SmokeColour,
            Opt::SmokeFade,
            Opt::BlocksAmount,
            Opt::BlocksSize,
            Opt::BlocksColour,
            Opt::BlocksFade,
            Opt::OtherAmount,
            Opt::OtherSize,
            Opt::OtherColour,
            Opt::OtherFade,
        ],
    ),
    (
        "horizon.pvp.header.particle_types",
        super::particle_types::ROWS,
    ),
    (
        "horizon.pvp.header.animations",
        &[
            Opt::HeldSize,
            Opt::HeldSide,
            Opt::HeldHeight,
            Opt::HeldDepth,
            Opt::HeldPitch,
            Opt::HeldYaw,
            Opt::HeldRoll,
            Opt::SwingSpeed,
            Opt::SwingIgnoresHaste,
            Opt::SwingIgnoresFatigue,
            Opt::SwingStays,
            Opt::SwingKeepsAngle,
            Opt::HandStays,
            Opt::UseSwing,
            Opt::MissSwing,
            Opt::RedArmour,
            Opt::HeartsBlinkHurt,
            Opt::OutlineAlways,
            Opt::BackwardsWalk,
            Opt::OldBlockArm,
            Opt::SteadyBowArms,
        ],
    ),
    (
        "horizon.pvp.header.old_hand",
        &[
            Opt::OldItemPlace,
            Opt::LunarItems,
            Opt::LunarBlock,
            Opt::OldThinBlocks,
            Opt::OldHeads,
            Opt::RodVersion,
            Opt::OldThirdPlace,
            Opt::OldMobPlace,
        ],
    ),
    (
        "horizon.pvp.header.old_moves",
        &[
            Opt::SwordBlockSide,
            Opt::SwordBlockHeight,
            Opt::SwordBlockDepth,
            Opt::SwordBlockPitch,
            Opt::SwordBlockYaw,
            Opt::SwordBlockRoll,
            Opt::SwordBlockSize,
            Opt::EatSide,
            Opt::EatHeight,
            Opt::EatDepth,
            Opt::EatPitch,
            Opt::EatYaw,
            Opt::EatRoll,
            Opt::EatSize,
            Opt::EatBob,
            Opt::EatSpeed,
            Opt::EatBeside,
            Opt::SwingSide,
            Opt::SwingHeight,
            Opt::SwingDepth,
            Opt::HandFollows,
        ],
    ),
    (
        "horizon.pvp.header.old_switch",
        &[
            Opt::EquipVersion,
            Opt::EquipSpeed,
            Opt::EquipFull,
            Opt::OldUseDip,
            Opt::BoatItems,
            Opt::AlwaysUseSwing,
            Opt::OffHandUseSwing,
            Opt::HideThrowSwing,
            Opt::HideEntitySwing,
            Opt::OneUse,
        ],
    ),
    (
        "horizon.pvp.header.old_world",
        &[
            Opt::Drops,
            Opt::DropsTilt,
            Opt::FlatFrames,
            Opt::FlatNoGlint,
            Opt::DroppedSide,
            Opt::DroppedHeight,
            Opt::DroppedDepth,
            Opt::DroppedPitch,
            Opt::DroppedYaw,
            Opt::DroppedRoll,
            Opt::DroppedSize,
            Opt::ThrownSide,
            Opt::ThrownHeight,
            Opt::ThrownDepth,
            Opt::ThrownPitch,
            Opt::ThrownYaw,
            Opt::ThrownRoll,
            Opt::ThrownSize,
            Opt::FireballSide,
            Opt::FireballHeight,
            Opt::FireballDepth,
            Opt::FireballPitch,
            Opt::FireballYaw,
            Opt::FireballRoll,
            Opt::FireballSize,
            Opt::ThrownEarly,
            Opt::EggSnow,
            Opt::PickupFeet,
            Opt::PickupHeight,
            Opt::NoPickup,
        ],
    ),
    (
        "horizon.pvp.header.old_colours",
        &[
            Opt::OldItemGlint,
            Opt::FullGlint,
            Opt::PotionGlint,
            Opt::OldDurability,
            Opt::OldRarity,
        ],
    ),
    (
        "horizon.pvp.header.old_screen",
        &[
            Opt::ThirdCrosshair,
            Opt::CrosshairShift,
            Opt::F3Crosshair,
            Opt::F3NoBack,
            Opt::F3Shadow,
            Opt::OldTab,
            Opt::OldEffects,
            Opt::OldTooltip,
            Opt::OldSlotHover,
            Opt::OldButtonText,
            Opt::ListEdges,
            Opt::OldChatPlace,
        ],
    ),
    (
        "horizon.pvp.header.old_body",
        &[
            Opt::SneakVersion,
            Opt::LongRise,
            Opt::SneakFeet,
            Opt::FallTilt,
            Opt::HurtTilt,
            Opt::LateHurtTilt,
            Opt::HeadSnap,
            Opt::DeadLimbs,
            Opt::ThinArmPlace,
            Opt::LockedBlockArm,
            Opt::WavyArms,
            Opt::MirrorSwing,
            Opt::OldCape,
            Opt::CapeFreeLean,
            Opt::CapeNoSwing,
            Opt::CapeOnBack,
            Opt::CapeSneak,
            Opt::RedCape,
            Opt::RedHand,
            Opt::HurtStyle,
        ],
    ),
    (
        "horizon.pvp.header.old_view",
        &[
            Opt::VoidFog,
            Opt::OldVoidLevel,
            Opt::DarkFog,
            Opt::OldWaterFog,
            Opt::OldWaterOverlay,
            Opt::BlueVoid,
            Opt::PlanarSky,
            Opt::NearSky,
            Opt::LowClouds,
            Opt::NearClouds,
            Opt::OldLightSides,
            Opt::OldFlames,
            Opt::HighFlames,
            Opt::HideSleeper,
            Opt::UpsideDown,
            Opt::OldCracks,
            Opt::SmoothParticles,
            Opt::BlendPotions,
            Opt::HighStrike,
            Opt::QuietIndicator,
            Opt::OldSplash,
            Opt::TitleAfterServer,
            Opt::ServerBobber,
        ],
    ),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub scale: f32,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub swing_moves: bool,
    pub swing_turns: bool,
    pub use_swing: bool,
    pub swing_path: [f32; 3],
    pub eat: Eat,
}
impl Held {
    const VANILLA: Self = Self {
        scale: 1.0,
        offset: [0.0; 3],
        rotation: [0.0; 3],
        swing_moves: true,
        swing_turns: true,
        use_swing: false,
        swing_path: [1.0; 3],
        eat: Eat::VANILLA,
    };
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eat {
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
    pub bob: f32,
    pub speed: f32,
    pub centring: f32,
    pub pitch: f32,
    pub roll: f32,
}
impl Eat {
    pub const VANILLA: Self = Self {
        offset: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1.0,
        bob: 1.0,
        speed: 1.0,
        centring: 0.6,
        pitch: 10.0,
        roll: 30.0,
    };
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
}
impl Moved {
    fn of(offset: [i16; 3], rotation: [i16; 3], size: i16) -> Option<Self> {
        (offset != [0; 3] || rotation != [0; 3] || size != 100).then(|| Self {
            offset: offset.map(share),
            rotation: rotation.map(f32::from),
            scale: share(size),
        })
    }
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    pub old: bool,
    pub lunar: bool,
    pub lunar_block: bool,
    pub thin: bool,
    pub heads: bool,
    pub rod: i16,
    pub block_offset: [f32; 3],
    pub block_rotation: [f32; 3],
    pub block_scale: f32,
}

fn colour(v: i16) -> Option<Colour> {
    match v {
        1.. => Colour::ALL.get(v as usize).copied(),
        _ => None,
    }
}
fn argb(v: i16) -> Option<u32> {
    colour(v).map(Colour::argb)
}
pub(super) fn rgb(v: i16) -> Option<[f32; 3]> {
    argb(v).map(|c| [16, 8, 0].map(|by| ((c >> by) & 255) as f32 / 255.0))
}
pub(super) fn share(v: i16) -> f32 {
    f32::from(v) / 100.0
}

impl Ported {
    pub(super) fn get(mut self, opt: Opt) -> i16 {
        self.slot(opt).map_or(0, |v| *v)
    }

    pub(super) fn parse(&mut self, key: &str, value: &str) -> bool {
        let Some(&(opt, _, kind)) = TABLE.iter().find(|(_, k, _)| *k == key) else {
            return false;
        };
        if let (Some(v), Some(slot)) = (kind.read(value), self.slot(opt)) {
            *slot = v;
        }
        true
    }

    pub(super) fn serialize(&self, out: &mut String) {
        use std::fmt::Write;
        for &(opt, key, kind) in TABLE {
            let _ = writeln!(out, "{key}:{}", kind.write(self.get(opt)));
        }
    }

    pub(super) fn switch(&self, opt: Opt) -> Option<bool> {
        (kind(opt) == Some(Kind::Switch)).then(|| self.get(opt) != 0)
    }

    pub(super) fn value(&self, opt: Opt) -> Option<String> {
        kind(opt)?.text(self.get(opt))
    }

    pub(super) fn cycle(&mut self, opt: Opt, back: bool) -> bool {
        let (Some(kind), Some(slot)) = (kind(opt), self.slot(opt)) else {
            return false;
        };
        *slot = kind.step(*slot, back);
        true
    }

    pub(super) fn apply(&self, look: &mut Look) {
        if *self == VANILLA {
            let vanilla = Look::default();
            look.world = vanilla.world;
            return;
        }
        look.world = self.world();
    }

    pub fn fakes_swing(&self) -> bool {
        self.swing_speed != 100
            || self.swing_ignores_haste != 0
            || self.swing_ignores_fatigue != 0
            || self.use_swing != 0
            || self.miss_swing != 0
            || self.always_use_swing != 0
            || self.off_hand_use_swing != 0
            || self.hide_throw_swing != 0
            || self.hide_entity_swing != 0
    }



    pub fn screen_looks(&self) -> u32 {
        [
            self.old_tooltip,
            self.old_slot_hover,
            self.old_button_text,
            self.list_edges,
            self.f3_no_back,
            self.f3_shadow,
            self.old_chat_place,
            self.old_durability,
            self.old_rarity,
            self.old_item_glint,
            self.old_water_overlay,
            self.old_splash,
            self.high_strike,
            self.smooth_particles,
            self.planar_sky,
            self.old_light_sides,
        ]
        .iter()
        .enumerate()
        .fold(0, |looks, (bit, on)| looks | u32::from(*on != 0) << bit)
    }



    pub fn dropped(&self) -> Option<Moved> {
        Moved::of(
            [self.dropped_side, self.dropped_height, self.dropped_depth],
            [self.dropped_pitch, self.dropped_yaw, self.dropped_roll],
            self.dropped_size,
        )
    }

    pub fn thrown(&self) -> Option<Moved> {
        Moved::of(
            [self.thrown_side, self.thrown_height, self.thrown_depth],
            [self.thrown_pitch, self.thrown_yaw, self.thrown_roll],
            self.thrown_size,
        )
    }

    pub fn fireball(&self) -> Option<Moved> {
        Moved::of(
            [self.fireball_side, self.fireball_height, self.fireball_depth],
            [self.fireball_pitch, self.fireball_yaw, self.fireball_roll],
            self.fireball_size,
        )
    }



    pub fn body_looks(&self) -> u32 {
        [
            self.sneak_feet,
            self.head_snap,
            self.dead_limbs,
            self.thin_arm_place,
            self.locked_block_arm,
            self.wavy_arms,
            self.mirror_swing,
            self.old_cape,
            self.cape_free_lean,
            self.cape_no_swing,
            self.cape_on_back,
            self.cape_sneak,
            self.red_cape,
            self.old_flames,
            self.upside_down,
            i16::from(self.upside_down == 2),
        ]
        .iter()
        .enumerate()
        .fold(0, |looks, (bit, on)| looks | u32::from(*on != 0) << bit)
    }

    pub fn hurt_texel(&self) -> u32 {
        match self.hurt_style {
            1 => u32::from_le_bytes([255, 0, 0, 255 - 153]),
            2 => u32::from_le_bytes([255, 0, 0, 255 - 127]),
            _ => 0,
        }
    }



    pub fn third_places(&self) -> u32 {
        (match self.old_third_place {
            0 => 0,
            1 => 1,
            _ => 2,
        }) | (u32::from(self.old_mob_place != 0) << 2)
            | (u32::from(self.rod_version == 1) << 3)
            | (u32::from(self.old_thin_blocks != 0) << 4)
            | (u32::from(self.old_block_arm != 0) << 5)
    }



    pub fn places(&self) -> Option<Places> {
        let any = self.old_item_place
            | self.lunar_items
            | self.lunar_block
            | self.old_thin_blocks
            | self.old_heads
            | self.rod_version;
        (any != 0).then(|| Places {
            old: self.old_item_place != 0,
            lunar: self.lunar_items != 0,
            lunar_block: self.lunar_block != 0,
            thin: self.old_thin_blocks != 0,
            heads: self.old_heads != 0,
            rod: self.rod_version,
            block_offset: [
                self.sword_block_side,
                self.sword_block_height,
                self.sword_block_depth,
            ]
            .map(share),
            block_rotation: [
                self.sword_block_pitch,
                self.sword_block_yaw,
                self.sword_block_roll,
            ]
            .map(f32::from),
            block_scale: share(self.sword_block_size),
        })
    }



    fn eat(&self) -> Eat {
        let lunar = self.lunar_items != 0;
        let centring = if lunar { 0.66 } else { 0.6 };
        Eat {
            offset: [self.eat_side, self.eat_height, self.eat_depth].map(share),
            rotation: [self.eat_pitch, self.eat_yaw, self.eat_roll].map(f32::from),
            scale: share(self.eat_size),
            bob: share(self.eat_bob),
            speed: share(self.eat_speed),
            centring: if self.eat_beside != 0 {
                centring + 0.68
            } else {
                centring
            },
            pitch: if lunar { 5.0 } else { 10.0 },
            roll: if lunar { 28.0 } else { 30.0 },
        }
    }

    pub fn held(&self) -> Option<Held> {
        if *self == VANILLA {
            return None;
        }
        let held = Held {
            scale: share(self.held_size),
            offset: [self.held_side, self.held_height, self.held_depth].map(share),
            rotation: [self.held_pitch, self.held_yaw, self.held_roll].map(f32::from),
            swing_moves: self.swing_stays == 0,
            swing_turns: self.swing_keeps_angle == 0,
            use_swing: self.use_swing != 0 || self.always_use_swing != 0,
            swing_path: [self.swing_side, self.swing_height, self.swing_depth].map(share),
            eat: self.eat(),
        };
        (held != Held::VANILLA).then_some(held)
    }

    pub fn particles(&self) -> Option<Tuning> {
        if *self == VANILLA {
            return None;
        }
        let tune = |amount, size, colour, fade| Tune {
            amount: share(amount),
            scale: share(size),
            colour: rgb(colour),
            fade_start: share(fade),
            ..Tune::NEUTRAL
        };
        let families = [
            tune(
                self.hits_amount,
                self.hits_size,
                self.hits_colour,
                self.hits_fade,
            ),
            tune(
                self.potions_amount,
                self.potions_size,
                self.potions_colour,
                self.potions_fade,
            ),
            tune(
                self.explosions_amount,
                self.explosions_size,
                self.explosions_colour,
                self.explosions_fade,
            ),
            tune(
                self.smoke_amount,
                self.smoke_size,
                self.smoke_colour,
                self.smoke_fade,
            ),
            tune(
                self.blocks_amount,
                self.blocks_size,
                self.blocks_colour,
                self.blocks_fade,
            ),
            tune(
                self.other_amount,
                self.other_size,
                self.other_colour,
                self.other_fade,
            ),
        ];
        let tuning = Tuning {
            families,
            types: None,
            shield: f32::from(self.particle_shield) / 10.0,
            full_bright: self.particle_bright != 0,
            replace_colour: self.particle_replace_colour != 0,
        };
        let neutral = Tuning {
            replace_colour: tuning.replace_colour,
            ..Tuning::NEUTRAL
        };
        (tuning != neutral).then_some(tuning)
    }

    fn world(&self) -> World {
        let border = |colour, opacity| Border {
            colour: argb(colour),
            opacity: share(opacity),
        };
        let mut w = World::default();
        w.hide_lightning = self.hide_lightning != 0;
        w.lightning = argb(self.lightning_colour);
        w.hide_fishing_line = self.hide_fishing_line != 0;
        w.fishing_line = argb(self.fishing_line_colour);
        w.fishing_line_width = share(self.fishing_line_width);
        w.hide_bobber = self.hide_bobber != 0;
        w.bobber = argb(self.bobber_colour);
        w.hide_hooked_bobber = self.hide_hooked_bobber != 0;
        w.border_still = border(self.border_still_colour, self.border_still_opacity);
        w.border_growing = border(self.border_growing_colour, self.border_growing_opacity);
        w.border_shrinking = border(self.border_shrinking_colour, self.border_shrinking_opacity);
        w
    }
}
