//! The scene contract: a frame is a pure function of its inputs (principles A to D).
//!
//! [`derive_frame`] takes the scene, the workspace snapshot, the navigation state, an explicit
//! clock and seed, the viewport, the mode and the assets, and returns the frame. It reads no
//! wall clock, no random source and no environment, and it changes none of its inputs: motion
//! is computed from the clock and the seed, and only decides which glyph a cell shows.

use super::assets::{AssetError, AssetStore, GlyphSet, LoadedAssets};
use super::buffer::FrameBuffer;
use super::events::WorkspaceSnapshot;
use super::navigator::NavigationState;
use super::scenes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneId {
    EvidenceDag,
    CodeTrace,
    MollyStatus,
}

impl SceneId {
    pub const ALL: [SceneId; 3] = [
        SceneId::EvidenceDag,
        SceneId::CodeTrace,
        SceneId::MollyStatus,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SceneId::EvidenceDag => "evidence-dag",
            SceneId::CodeTrace => "code-trace",
            SceneId::MollyStatus => "molly-status",
        }
    }

    pub fn parse(name: &str) -> Option<SceneId> {
        SceneId::ALL.into_iter().find(|scene| scene.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    Ansi,
    ReducedMotion,
    Colorless,
    Plain,
    Json,
}

impl RenderMode {
    pub const ALL: [RenderMode; 5] = [
        RenderMode::Ansi,
        RenderMode::ReducedMotion,
        RenderMode::Colorless,
        RenderMode::Plain,
        RenderMode::Json,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RenderMode::Ansi => "ansi",
            RenderMode::ReducedMotion => "reduced-motion",
            RenderMode::Colorless => "colorless",
            RenderMode::Plain => "plain",
            RenderMode::Json => "json",
        }
    }

    pub fn parse(name: &str) -> Option<RenderMode> {
        RenderMode::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// Only `ansi` animates. Every other mode shows the same glyph at every tick.
    pub fn animates(self) -> bool {
        self == RenderMode::Ansi
    }

    /// `ansi` and `reduced-motion` write SGR color sequences.
    pub fn colored(self) -> bool {
        matches!(self, RenderMode::Ansi | RenderMode::ReducedMotion)
    }

    /// `plain` and `json` draw with the ASCII glyph set.
    pub fn ascii(self) -> bool {
        matches!(self, RenderMode::Plain | RenderMode::Json)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub cols: u16,
    pub rows: u16,
}

/// The visual clock. `tick_ms` drives motion and the code trace; nothing reads the wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderClock {
    pub tick_ms: u64,
    pub frame_index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneContract {
    pub scene: SceneId,
    pub seed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedFrame {
    pub scene: SceneId,
    pub mode: RenderMode,
    pub viewport: Viewport,
    /// The clock the frame was drawn at, which is the paused tick while navigation is paused.
    pub clock: RenderClock,
    pub seed: u64,
    pub buffer: FrameBuffer,
    /// SHA-256 over the cells, the scene and the mode. The clock and seed are reported beside
    /// it, not inside it, so two ticks that draw the same cells have the same digest.
    pub digest: String,
}

/// What a scene reads while it draws.
pub struct SceneContext<'a> {
    pub snapshot: &'a WorkspaceSnapshot,
    pub nav: &'a NavigationState,
    pub clock: RenderClock,
    pub seed: u64,
    pub mode: RenderMode,
    pub assets: &'a LoadedAssets,
    pub glyphs: &'a GlyphSet,
}

impl SceneContext<'_> {
    /// Which of `frames` motion frames to show for `lane` (a worker, say) at this tick: always 0
    /// when the mode does not animate. The seed only shifts the phase of each lane.
    pub fn motion_frame(&self, period_ms: u64, frames: usize, lane: u64) -> usize {
        if !self.mode.animates() || frames == 0 || period_ms == 0 {
            return 0;
        }
        let offset = mix(self.seed ^ lane.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let step = (self.clock.tick_ms / period_ms).wrapping_add(offset);

        usize::try_from(step % frames as u64).unwrap_or(0)
    }
}

/// SplitMix64: a fixed mixing function, so the same seed gives the same phases everywhere.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Derive one frame. The same inputs give the same cells and the same digest.
pub fn derive_frame(
    contract: &SceneContract,
    snapshot: &WorkspaceSnapshot,
    nav: &NavigationState,
    clock: RenderClock,
    viewport: Viewport,
    mode: RenderMode,
    assets: &AssetStore,
) -> Result<RenderedFrame, AssetError> {
    let loaded = assets.get()?;
    let clock = nav.visual_clock(clock);
    let glyphs = if mode.ascii() {
        &loaded.glyphs.ascii
    } else {
        &loaded.glyphs.unicode
    };
    let context = SceneContext {
        snapshot,
        nav,
        clock,
        seed: contract.seed,
        mode,
        assets: &loaded,
        glyphs,
    };
    let mut buffer = FrameBuffer::new(viewport.cols, viewport.rows);
    scenes::draw(contract.scene, &context, &mut buffer);
    let digest = buffer.digest(&[("scene", contract.scene.name()), ("mode", mode.name())]);

    Ok(RenderedFrame {
        scene: contract.scene,
        mode,
        viewport,
        clock,
        seed: contract.seed,
        buffer,
        digest,
    })
}
