//! Where the picture sits in the viewer. Points are measured from the middle of the window.

const MOST: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// 1 shows the whole picture.
    pub scale: f32,
    pub offset: [f32; 2],
}

impl Default for Zoom {
    fn default() -> Self {
        Self { scale: 1.0, offset: [0.0, 0.0] }
    }
}

impl Zoom {
    pub fn is_zoomed(self) -> bool {
        self.scale > 1.001
    }

    /// Multiplies the scale, keeping what is under `at` where it is.
    pub fn by(self, factor: f32, at: [f32; 2], fit: [f32; 2], stage: [f32; 2]) -> Self {
        self.to(self.scale * factor, at, fit, stage)
    }

    pub fn to(self, scale: f32, at: [f32; 2], fit: [f32; 2], stage: [f32; 2]) -> Self {
        let scale = scale.clamp(1.0, MOST);
        let grown = scale / self.scale;
        let offset = [0, 1].map(|axis| at[axis] - (at[axis] - self.offset[axis]) * grown);
        Self { scale, offset }.held(fit, stage)
    }

    pub fn pan(self, by: [f32; 2], fit: [f32; 2], stage: [f32; 2]) -> Self {
        let offset = [0, 1].map(|axis| self.offset[axis] + by[axis]);
        Self { offset, ..self }.held(fit, stage)
    }

    /// A picture smaller than the window stays centred, a larger one never leaves a gap.
    pub fn held(self, fit: [f32; 2], stage: [f32; 2]) -> Self {
        let offset = [0, 1].map(|axis| {
            let room = ((fit[axis] * self.scale - stage[axis]) / 2.0).max(0.0);
            self.offset[axis].clamp(-room, room)
        });
        Self { offset, ..self }
    }
}

/// The size a picture opens at: whole, with room for the controls. Vectors may grow, photos not.
pub fn fitted(natural: [f32; 2], stage: [f32; 2], grows: bool) -> [f32; 2] {
    let [width, height] = natural.map(|side| side.max(1.0));
    let room = [stage[0] * 0.92 - 96.0, (stage[1] * 0.86).min(stage[1] - 160.0)];
    let scale = (room[0].max(48.0) / width).min(room[1].max(48.0) / height);
    let scale = if grows { scale } else { scale.min(1.0) };
    [width * scale, height * scale]
}
