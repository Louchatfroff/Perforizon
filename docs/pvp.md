# PvP & HUD

Settings PvP players expect from a client, on **Options → Horizon Settings... → PvP & HUD...**. Every one is
off by default: a fresh install looks exactly like vanilla 26.4.1, and turning one off restores vanilla.

## Fair play

Apart from **Combat help and effects** (below), nothing here plays for the player. This page leaves out, on
purpose: entities on the minimap, freelook, and auto-clicking or any other automatic action. The HUD widgets read
only what this client already has: they send no packet and ask the server nothing, so an anticheat sees nothing new.
The reach widget measures your own last hit and never changes reach.
Three options do see further than vanilla would at that moment, and some strict servers ban fog or light
changes: clear water and clear lava (below), and a fixed time of day, whose sky light brightens a night.
They are off by default; check a server's rules before turning them on there.
Most features are built from what they visibly do. The ones translated from a mod are in files of their own, which
name the mod's author and licence, and in `THIRD_PARTY_NOTICES.md`.

The **Combat help and effects** options go further than these limits. All are off by default. Some can get you
**banned**, so check a server's rules before you turn them on:

- **Hitboxes through walls** show players and mobs behind blocks. Servers treat this as ESP, a cheat. Do not use
  it on a server that does not allow it in writing.
- **Crystal optimizer** and **Anchor optimizer** remove the crystal or the anchor before the server answers, so you
  can aim and place sooner. Some servers ban them.
- **Hitboxes** (without walls) mark the aimed box in red, which F3+B does not do. Some servers ban hitbox mods.
- **Elytra optimizer**, **Hit prediction** and **Projectile trails** are a smaller risk, but strict servers can
  refuse them.

## Where it lives

| Part | Code |
|---|---|
| Settings, parsing, the page's rows | `crates/horizon-client-render/src/pvp.rs` (stored in `horizon-extras.txt`, see [extras.md](extras.md)) |
| The page | `pvp_ui.rs` (`Page::Pvp`) on the settings shell: a page for each header of `pvp::rows()`, HUD widgets first, with a search over all of them |
| Game glue | `crates/horizon-client/src/game/entities/pvp.rs` |
| What the engine draws differently | `horizon_hooks::look` (`Look`, PvP & HUD's fields set each frame from the options by `Pvp::apply`); the engine reads it only in `game/interface/look.rs`, under the `Game::pvp_*` names in `game/entities/pvp.rs` |

## Crosshair (`crosshair`, default off)

- Shape (cross, T, X, circle, square, dot only), arm size 1-12, gap 0-8, thickness 1-4 GUI pixels, a
  colour (Inverted, as vanilla's crosshair blends, or a solid one), a black outline and a centre dot.
- Its first settings draw vanilla's crosshair: a 15-pixel cross, one pixel thick, inverting what is under it.
- Colour on entities: another colour while the crosshair is on a living entity, the same target vanilla's
  attack indicator reads (`crosshairPickEntity`).
- The attack indicator, the F3 axes and the spectator rules stay vanilla's; only the sprite is replaced.
- Cost: the pixels are worked out once per settings change (`CrosshairCache`); a frame adds a few quads.

## Block outline (`outline`, default off)

- Colour (solid), opacity 10-100%, thickness 1-4 times vanilla's width, and an optional fill that tints the
  targeted block's faces at 25%. Turned on, its first settings are vanilla's: black at 40%, vanilla's width.
- With Accessibility's high contrast outline, the colour replaces the bright stroke and the black one stays.
- The fill draws each box of the block's shape (`getShape`, the boxes the outline's edges come from) as
  translucent faces after translucent terrain, 0.002 out from the block. Only while the outline shows.
- Cost: the stroke is vanilla's draw with another colour and width; the fill adds at most a few dozen quads.

## Hit colour (`hit`, default off)

- The colour hurt mobs and players flash, and how much of it covers them (0-100%). Its first settings are
  vanilla's: `OverlayTexture`'s red over 30%.
- The texel rides in the frame's uniforms (`colored_count.y`, 0 for vanilla's), so changing it costs nothing.
- Shader packs keep vanilla's red (`pack_entities::entity_color`).

## HUD widgets (each default off)

Boxes in the screen corners, placed like the minimap and mods' boxes (`extras_hud::Corners`), each in a corner of
its own, with an optional dark background (on by default). F3's debug screen takes the top corners as it does from
mods' boxes. Code: `crates/horizon-pvp-hud/src/pvp_hud.rs` (lines, cache, layout) and `game/entities/pvp.rs`.

- **Armour** (bottom right): each piece worn, head first, with the uses left as a number or a percent, coloured
  like the item's durability bar (green to red). Only what the inventory already shows.
- **Effects** (top right): icon, name and level, time left, for every active effect; in place of vanilla's
  icons there (`Hud.extractEffects`), as the inventory's effect panels show them.
- **Held item count** (bottom right): how many of the held item the inventory and off hand hold; with a bow or
  crossbow, the arrows. Hidden for a single item.

Cost: a widget keeps its lines (`pvp_hud::Widget`) and rebuilds them only when what it shows changes (a piece
takes damage, an effect's second ticks, the count changes); a frame reads a few slots, compares, and adds the
box's quads. With nothing changing, a frame allocates nothing.
- **Ping** (top left): the latency the server's player list reports for you (the tab list's bars as a number); nothing until the server's first latency update, up to 30 s after joining.
  Multiplayer only.
- **Coordinates** (top left): block position and the direction faced (`Direction.fromYRot`), as F3 shows them.
  Hidden whenever F3 is reduced (`reducedDebugInfo`: the option, the game rule or the server), so it never shows
  what the server hides.
- **Server address** (top left): the address you joined (`net::shown_address`: invite codes stay hidden).
  Multiplayer only.
- **Combo counter** (top left): your hits in a row, each counted when the server reports an entity hurt with you
  as the damage's direct entity (`ClientboundDamageEventPacket`: melee and spear hits, not arrows or fire). A
  report that names no attacker counts once, within a second of a swing at that entity. Back to 0 when you are hurt or
  3 seconds pass without a hit. It counts what the game already shows (the target's hurt flash).
- **FPS** (`hudFps`, top left): the frames drawn in the last second, as F3's first line counts them.
- **Clicks per second** (`hudCps`, top left): your left and right presses in the last second, "CPS: 8 | 3".
  Counted from the mouse buttons while playing (no screen open); nothing is sent for them.
- **Keystrokes** (`hudKeys`, bottom left): W A S D, both mouse buttons with their clicks per second, and jump,
  lit while held. The letters follow your key bindings.
- **Clock** (`hudClock`, top right): your computer's local time, HH:MM.
- **Reach** (`hudReach`, top left): for 3 seconds after you hit an entity, how far from your eyes the hit
  landed (the pick's distance to its box), "Reach: 2.87". It reads the pick the attack already used.
- **Speed** (`hudSpeed`, top left): your speed across the ground in blocks per second, over the last quarter
  second; a teleport reads 0.
- **Saturation** (`hudSaturation`, bottom right): the hidden food reserve, "Saturation: 5.2", from the health packet
  vanilla receives too. Hidden in Creative.
- **Item cooldowns** (`hudCooldowns`, bottom right): the seconds left, to a tenth, on each item you carry that is
  cooling down (the shade vanilla draws on its slot). One line per cooldown group.
- **Session time** (`hudSession`, top right): how long the game has been open.
- **Stopwatch** (`hudStopwatch`, top right): the **Stopwatch key** (`hudStopwatchKey`, unbound at first) starts it,
  stops it, then sets it back to zero. The key does nothing while the widget is off.
- **Compass** (`hudCompass`, top left): the eight directions on a band, the one you face in the middle. Hidden
  when F3 is reduced, as the coordinates are.
- **Resource packs** (`hudPacks`, top left): the packs you turned on, topmost first. A server's own pack is not
  listed.

Each `hud…` option has a `hud…Corner` beside it. With every widget off, a frame costs one test of the options.

Style, for every widget: **Background opacity** (`hudOpacity`, 0 to 100, default 47, under the background
switch), **Text colour** (`hudTextColour`, default white; coloured lines such as durability keep their colour)
and **Text shadow** (`hudShadow`, default on).

Layout: a widget moved by hand stays where it was put, as `hudPlace:<widget>,<x>,<y>,<scale>` lines (`x` and `y`
are fractions of the room the screen leaves beside the widget, so it stays on screen after a resize; `corner` instead of them keeps the corner; scale in
percent, 50 to 200). Widgets without such a line keep their corner. `pvp_hud::Layout`, `pvp_hud::snap`.

**HUD editor**: the **Edit HUD** button at the top of the PvP & HUD page, over the preset (in a world), or the **HUD editor key** (unbound by
default). The game pauses where it can; each widget that is on gets a frame. Drag one anywhere: it snaps to the
screen's edges and middle and to the other widgets' edges (the guides show where). The mouse wheel over a widget
scales it by 10%, a right click puts it back in its corner at 100%, and the buttons set the text colour, shadow,
background and its opacity, put every widget back in its corner at 100% (Reset), or close the editor (Esc too). The layout is saved when it closes.
Code: `game/interface/hud_editor.rs`.

## Enchantment levels as numbers (`numericEnchants`, default off)

`Enchantment.getFullname` with the level as a number ("Sharpness 5", also past vanilla's numerals: "Sharpness 255")
wherever the client names an enchantment (tooltips, the enchanting table's hint). A one-level enchantment still has
none ("Mending"). Code: `horizon_items::enchant::set_numeric_levels`, set each frame from the option.

## Enchantment glint colour (`glintColour`, default off)

The glint's shimmer in a solid colour: each sample's brightest channel over the colour, so the pattern, speed
and strength stay vanilla's (`entity.wgsl` `tinted_glint` for items in the world, held and worn armour,
`hud.wgsl` for items in the GUI). The colour rides in uniforms (`colored_count.z`, the HUD's `end_portal[2].yzw`),
so it costs nothing. Resource packs' core shaders and OptiFine CIT glints keep their own colours.

## Visual tweaks (each default off)

| Option | Key | What it does |
|---|---|---|
| Lower fire | `lowFire` (0-80%) | Moves the first-person fire overlay (`ScreenEffectRenderer.renderFire`) down by that share of its height. |
| Shield size | `shieldSize` (50-100%) | Scales the first-person shield toward the hand holding it. |
| Totem animation size | `totemSize` (25-100%) | Scales the totem of the item activation animation about its centre. |
| Clear water | `clearWater` | Water fog as vanilla's after 30 seconds under water (water vision 1), from the first tick. |
| Clear lava | `clearLava` | Lava fog as vanilla's with Fire Resistance (0 to 5 blocks), without the effect. |
| Snap camera on sneak | `sneakSnap` | Sneaking moves the eye height down at once instead of easing halfway each tick (`Camera.tick_with_eye_height`), as 1.8.9 did. |
| Critical and enchanted hit particles | `hitParticles` (1-4) | Shows a critical or enchanted hit's particles that many times. 1 is vanilla's. |
| 1.8 crouch pose | `legacyCrouchPose` | In third person, a crouching humanoid bends as 1.8.9's `ModelBiped` did: the legs rise 3 and the head drops 1 (`crouch_offsets`), instead of vanilla sinking the body, arms and head. |

Both fog options stop at the clearest view vanilla itself gives, but they give it at once: 96 blocks of water
on entering instead of 24, and 5 blocks of lava without the effect instead of 1. That is an edge in a fight
(see Fair play).
There is no "no hurt camera" option: vanilla's Accessibility → Damage Tilt already sets the shake from 0 to 100%.

## Your view: time of day and weather (`viewTime`, `viewWeather`, default the world's)

The time of day (morning, noon, sunset, midnight) and the weather (clear, rain, thunder) this player sees. Only
the frame changes: the sky's colours, sun, moon and stars, the sky's light in the lightmap, the rain and its
fog (`Game::view_day_time`, `Game::view_weather` in `game/entities/pvp.rs`, from the look). The world's `day_time` and weather, and all
that plays by them (mobs, crops, beds, riptide, rain sounds), stay the server's, and nothing is sent to it.
The moon keeps the world's phase. Only a client of a server draws it (single player's window is one), in the
Overworld.

## Chat (each default off)

| Option | Key | What it does |
|---|---|---|
| Timestamps | `chatTimestamps` | The local time a message came in, before it, in grey (`horizon.chat.timestamp`). |
| Compact chat | `chatCompact` | A message equal to the one before it (same text, kind and tag, neither signed) raises that one's count, "(x3)", instead of adding lines. |
| Copy on click | `chatCopy` | In the open chat, a click on a message where the click has no action of its own copies the message's text (without time or count). |
| Chat search | `chatSearch` | Ctrl+F in the open chat: the box takes a query and only the messages holding it (any case) show. Enter, Esc or Ctrl+F again stops. |

They change how `chat::Chat` lays its lines out (`ChatQol`, `set_search`): the 100 messages it keeps are the same,
so turning an option off shows them as before. Code: `chat.rs`, `game/interface/chat.rs`.

## Combat feel (`combatFeel`, default Modern)

**Legacy (1.8.9)** draws fights as 1.8.9 did, from its own client (`ItemRenderer`, read for the numbers only):
the item held in first person sits, swings, eats, drinks and draws a bow along 1.8.9's poses, a sword is held up
to block while you hold use (with nothing in the off hand drawn), and the hand doesn't dip after each hit. The
attack indicator is hidden unless **Attack indicator in Legacy** (`combatIndicator`) keeps it. Items whose
resource pack moves them in hand, and the ones 1.8.9 didn't have (crossbow, trident, spear, brush...), keep
26.3's poses. 1.8.9 tinted no armour red on a hit, so the hurt flash is the same in both.
Legacy also leaves out what 1.9 added around a hit: the sweep arc and the damage hearts a server sends, and
with **1.8 hit sounds** (`combatSounds`) the `entity.player.attack.*` sounds (strong, weak, crit, sweep,
knockback, no damage); hurt sounds and crit particles stay. `pvp::Combat`.

## 1.8 combat in worlds you host (`combatRules`, default off)

The other options only change the look; this one changes the rules, so it applies only where Horizon is the
server: single player (its server thread) and the worlds you open to LAN, at once when switched, and a dedicated
server whose `server.toml` has `[combat]` `legacy = true` ([hosting.md](hosting.md)). Servers you join keep their
own rules. The rule is the server's (`horizon_hooks::server_rules`): this option sets it in a world you host
and `server.toml` on a dedicated server, while the Legacy sound and particle filters above stay the client's
and never change what the server resolves. Melee hits follow 1.8.9's `EntityPlayer.attackTargetEntityWithCurrentItem`:

- no attack cooldown (every hit is full strength) and no sweep;
- weapon damage as in 1.8.9: base 1, plus 4 for a sword, 3 for an axe, 2 for a pickaxe, 1 for a shovel, plus the
  material (wood and gold 0, stone 1, iron 2, diamond 3; netherite 4 and copper 1, which 1.8.9 didn't have);
  items 1.8.9 didn't have (trident, mace...) keep 26.3's damage;
- Strength multiplies by 1 + 1.3 per level, Weakness subtracts 0.5 per level;
- Sharpness adds 1.25 per level, Smite and Bane of Arthropods 2.5 per level against their targets;
- a critical hit (×1.5) needs a fall, not a charge, and can be a sprinting hit.
- knockback on players as `EntityLivingBase.knockBack`: it lifts a player in the air too (combos), and knockback
  resistance is a chance to take none instead of a cut; the sprint and Knockback push is added on top (0.1 up)
  instead of halving the motion first.

Code: `crates/horizon-client/src/legacy_combat.rs` (the formulas, with their 1.8.9 sources),
`game/world/legacy_rules.rs`; `lan_e2e.py --check legacy-pvp` measures it between two games.

It is only the look: the client sends a server exactly what Modern sends (same attacks, same timing, no
block-hit packets), so vanilla servers and their anticheats see nothing new. Code: `first_person.rs`
(`legacy_item_pose`), the hand in `game.rs`.

## Combat help and effects (each default off)

Code: `game/entities/pvp_assist.rs`, `horizon-client-render/src/pvp/assist.rs`.

| Option | Key | What it does |
|---|---|---|
| Hit prediction | `hitPrediction`, `hitPredictionSound` | A mob or player you hit flashes at once; the server's copy of the flash, and of the sound, is dropped. |
| Crystal optimizer | `crystalOptimizer` | An End crystal you hit is removed at once and comes back after 1.5 s if the server kept it. |
| Anchor optimizer | `anchorOptimizer` | A charged respawn anchor you set off where anchors explode is removed at once. |
| Elytra optimizer | `elytraOptimizer` | Gliding ends at once when no glider is worn. |
| Damage flash | `damageFlash` | A red flash of 0.35 s when you are hurt. |
| TNT countdown | `explosionCountdown` | Seconds left above lit TNT, first person, within 64 blocks. Not shown when blocks hide the TNT: a ray from the eyes to its middle or its top must meet no block that stops movement, so glass hides it too. Blocks without collision do not (powder snow, for example). |
| Hitboxes | `hitboxes`, `hitboxBehindWalls` | White boxes on mobs, players and projectiles, red on the aimed one, optionally through walls. |
| Projectile trails | `projectileTrails` | Two seconds of path behind arrows, pearls and potions. |
| Particle filter | `hideExplosionParticles`, `hideSmokeParticles`, `hidePotionParticles` | Those particles are not added. |
| Hide totem animation | `hideTotem` | The totem activation item is scaled to nothing. |

Two HUD widgets come with them: **PvP item counter** (`hudItems`: totems, pearls, crystals, red below two) and
**Sprint and sneak status** (`hudToggles`).

## Screen texts (each default off)

Set in `pvp/assist.rs`, read by the engine from `Look::overlays`.

| Option | Key | What it does |
|---|---|---|
| Hide scoreboard | `hideScoreboard` | The sidebar is not drawn. |
| Hide scoreboard numbers | `hideScoreboardNumbers` | The sidebar's plain numbers are left out and the box narrows. A text the server puts in their place stays. |
| Hide titles, Small titles | `hideTitles`, `smallTitles` | Titles and subtitles are not drawn, or are at half size. The action bar does not change. |
| Hide boss bars, Small boss bars | `hideBossBars`, `smallBossBars` | Boss bars are not drawn, or are at half size. |
| Ping numbers in the player list | `tabPing` | The latency in milliseconds in place of the bars: green below 150, yellow below 300, then red. The bars stay where the number does not fit. A mod that draws the column itself comes first. |

## World effects (each default off)

Set in `pvp/ported.rs`, read by the engine from `Look::world`. Code: `render_tweaks.rs`, translated from Render Tweaks.
Only the drawing changes.

| Option | Key | What it does |
|---|---|---|
| Lightning bolts | `hideLightning`, `lightningColour` | Not drawn, or in another colour. The sky's flash and the thunder stay. |
| Fishing lines | `hideFishingLine`, `fishingLineColour`, `fishingLineWidth` (10-500%) | Not drawn, in another colour, or wider. |
| Bobbers | `hideBobber`, `bobberColour` | Not drawn, or tinted. |
| Hide a bobber hooked on you | `hideHookedBobber` | In first person only. It clears your view: check a server's rules. |
| World border | `border{Still,Growing,Shrinking}Colour`, `border{Still,Growing,Shrinking}Opacity` (0-100%) | Its colour and opacity in each state. At 0% it is not drawn, and only the red edges of the screen warn you. |

Left out on purpose: hidden grass and plants (they would show a player who hides there), and block fire below its height.

## Particles (each default off)

Set in `pvp/ported.rs`. `Ported::particles` gives the engine its table (`particles/tuning.rs`), or none while every
particle option is vanilla's: the engine then does no more work than one check. Your hits' extra particles are in
`game/entities/hit_effects.rs`. Both files are translated from Overflow Particles. Only the drawing changes, no packet is
sent, and native mods' and resource packs' own particles keep their look.

| Option | Key | What it does |
|---|---|---|
| Particle shield | `particleShield` (0-50 tenths of a block) | Particles this close to your eyes are not drawn. |
| Bright particles | `particleBright` | Particles ignore the light, except block particles. |
| Hide my potion particles | `hideOwnPotions` | Your own effects' particles, in first person only. |
| Hide running or landing particles | `hideRunningParticles`, `hideLandingParticles` | The block particles under a runner or a hard landing. |
| Always show critical or enchanted hit particles | `alwaysCritical`, `alwaysEnchanted`, `hitEffectsOn` (`every_hit`, `hurt_before`, `real_damage`) | Adds the particles your hit did not have. They then tell you nothing about the hit. |
| Hits, potions, explosions, smoke, blocks, others | `{hits,potions,explosions,smoke,blocks,other}Particle{Amount,Size,Colour,Fade}` | The share drawn (0-100%), the size (50-500%), a tint, and where in their life they start to fade. `particleReplaceColour` replaces the colour instead of tinting it. |

Left out on purpose: particles that go through blocks, and block particles bigger or in greater number than vanilla's (they
could show where a player is), and blend modes.

## Animations (each default off)

Set in `pvp/ported.rs`, translated from Overflow Animations: `game/entities/old_animations.rs` (the hand) and
`mobs/old_looks.rs` (players). Only the picture changes. The real swing (`Game::swing`) keeps its timing and its packets;
the options below draw a second one (`PvpState::shown_swing`).

| Option | Key | What it does |
|---|---|---|
| Held item size, position and angles | `heldSize` (25-200%), `heldSide`, `heldHeight`, `heldDepth` (hundredths of a block), `heldPitch`, `heldYaw`, `heldRoll` (degrees) | First person only. Maps and the empty hand do not follow. |
| Swing speed shown | `swingSpeed` (25-400%), `swingIgnoresHaste`, `swingIgnoresFatigue` | The time between two hits stays. |
| No swing movement or rotation, no hand sway | `swingStays`, `swingKeepsAngle`, `handStays` | First person only. |
| Swing while you use an item | `useSwing` | Drawn while attack is held on a block. No block breaks. |
| Swing after a missed hit | `missSwing` | Drawn for the clicks ignored in the 10 ticks after a miss. |
| Red armour when hurt | `redArmour` | Its glint is hidden while it is red. |
| Hearts blink only when hurt | `heartsBlinkHurt` | |
| Block outline in all game modes | `outlineAlways` | Adventure and Spectator too. |
| Old backwards walk | `backwardsWalk` | You and other players, not a replay's camera player. |
| Old block arm | `oldBlockArm` | Third person, not for shields. |
| Steady bow arms | `steadyBowArms` | Third person: no sway, swing or crouch on the arms. |

Left out on purpose: what changes the game or the view (mining reset on use, sneak eye height, camera position), the mod's
server functions, and hit particles for a click that did not hit.

## PvP preset

The **PvP preset** button (first on the PvP & HUD page and on Horizon Extras) turns on, in one click: the custom
crosshair, the armour and effects widgets, vanilla's Toggle Sprint and Toggle Sneak (Controls), lower fire (40% unless
already set), and the official FPS counter and keystrokes (with CPS) native mods when they are installed
(`pvp::PRESET_MODS`). It only turns things on and keeps each option's own settings, so any of them can be turned
back off by hand. Code: `pvp::apply_preset`.
