//! Posición de la franja respecto a la barra de tareas. Sin llamadas a Windows, para poder probarla.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn is_vertical(&self) -> bool {
        self.height() > self.width()
    }

    pub fn contains(&self, other: &Area) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }

    /// Parte de `self` que cae dentro de `other`, como ancho y alto.
    pub fn visible_in(&self, other: &Area) -> (i32, i32) {
        (
            (self.right.min(other.right) - self.left.max(other.left)).max(0),
            (self.bottom.min(other.bottom) - self.top.max(other.top)).max(0),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    NearTray,
    /// Distancia al inicio de la barra en píxeles reales.
    Offset(i32),
}

/// Esquina superior izquierda de una franja de `size` dentro de `bar`.
pub fn place(bar: Area, tray: Option<Area>, size: (i32, i32), anchor: Anchor, scale: f32) -> (i32, i32) {
    let px = |value: f32| (value * scale).round() as i32;
    let vertical = bar.is_vertical();
    let (start, end, length) = if vertical { (bar.top, bar.bottom, size.1) } else { (bar.left, bar.right, size.0) };
    let wanted = match anchor {
        Anchor::Offset(offset) => start + offset,
        Anchor::NearTray => {
            // Si Windows no expone la bandeja se deja un margen parecido al suyo.
            let limit = match tray {
                Some(tray) if vertical => tray.top,
                Some(tray) => tray.left,
                None => end - px(if vertical { 180.0 } else { 300.0 }),
            };
            limit - length - px(4.0)
        }
    };
    let along = wanted.min(end - length).max(start);
    if vertical {
        (bar.left + (bar.width() - size.0) / 2, along)
    } else {
        (along, bar.top + (bar.height() - size.1) / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Area = Area { left: 0, top: 1032, right: 1920, bottom: 1080 };
    const TRAY: Area = Area { left: 1600, top: 1032, right: 1920, bottom: 1080 };

    #[test]
    fn sits_left_of_the_tray() {
        assert_eq!(place(BAR, Some(TRAY), (200, 48), Anchor::NearTray, 1.0), (1396, 1032));
    }

    #[test]
    fn never_leaves_the_bar() {
        assert_eq!(place(BAR, None, (200, 48), Anchor::Offset(9999), 1.0).0, 1720);
        assert_eq!(place(BAR, None, (200, 48), Anchor::Offset(-50), 1.0).0, 0);
        assert_eq!(place(BAR, None, (4000, 48), Anchor::NearTray, 1.0).0, 0);
    }

    #[test]
    fn follows_a_vertical_bar() {
        let bar = Area { left: 0, top: 0, right: 62, bottom: 1080 };
        let tray = Area { left: 0, top: 900, right: 62, bottom: 1080 };
        assert_eq!(place(bar, Some(tray), (62, 120), Anchor::NearTray, 1.0), (0, 776));
    }
}
