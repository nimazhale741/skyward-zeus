//! The brightness the panel gives the light around it, by the curve of the
//! phone's own system: the display device configuration's own table, as the
//! system's brightness service reports it running.

/// The lights at which the system names a brightness, from none at all to
/// the brightest it measures.
const SYSTEM_LUX: [u32; 108] = [
    0, 1, 2, 4, 6, 8, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75,
    80, 85, 90, 95, 100, 120, 140, 160, 180, 200, 220, 240, 260, 280, 300, 320, 340, 360, 380, 400,
    420, 440, 460, 480, 500, 700, 900, 1100, 1300, 1500, 1700, 1900, 2000, 2500, 3000, 3500, 4000, 4500, 5000, 5500,
    6000, 6500, 7000, 7500, 8000, 8500, 9000, 9500, 10000, 10500, 11000, 11500, 12000, 12500, 13000, 13500, 14000, 14500, 15000, 16000,
    17000, 18000, 19000, 20000, 21000, 22000, 23000, 24000, 25000, 26000, 27000, 28000, 29000, 30000, 35000, 40000, 45000, 50000, 55000, 60000,
    65000, 70000, 75000, 80000, 85000, 90000, 95000, 100000,
];

/// How bright the panel is at each of those lights, as a share of its whole
/// range: the system's own values, which stop at the normal maximum and
/// leave the rest of the range to the high brightness mode it keeps for
/// strong sunlight.
const SYSTEM_LEVELS: [f32; 108] = [
    0.002197534, 0.0032352582, 0.003906727, 0.009888903, 0.012086436,
    0.014772311, 0.016908802, 0.022890976, 0.029422538, 0.03790746,
    0.040410206, 0.040898543, 0.040898543, 0.040898543, 0.041386887,
    0.041386887, 0.041386887, 0.04187523, 0.04187523, 0.04242461,
    0.04242461, 0.04242461, 0.04242461, 0.042912953, 0.042912953,
    0.043401293, 0.044377975, 0.04492736, 0.045415703, 0.04639238,
    0.04688072, 0.047918443, 0.04840679, 0.04938347, 0.049932852,
    0.050421193, 0.051886216, 0.052374557, 0.052923944, 0.05390062,
    0.05438896, 0.055426687, 0.055915028, 0.056891706, 0.05792943,
    0.06842876, 0.07837871, 0.08991576, 0.10236846, 0.11286779,
    0.12837262, 0.13990965, 0.1474179, 0.18440971, 0.19991454,
    0.20821632, 0.21657918, 0.22488093, 0.23324382, 0.2415456,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848, 0.24990848, 0.24990848,
    0.24990848, 0.24990848, 0.24990848,
];

/// How bright the panel is to be at its brightest, from 0 to 1 of its whole
/// range, in light of `lux`, by the curve of the phone's own system: the
/// brightness it names at no light at all and then at each of the lights in
/// [`SYSTEM_LUX`], and in between as far along as the light is.
pub fn level(lux: f32) -> f32 {
    if !lux.is_finite() || lux <= 0.0 {
        return SYSTEM_LEVELS[0];
    }
    let Some(at) = SYSTEM_LUX.iter().position(|&light| lux < light as f32) else {
        return SYSTEM_LEVELS[SYSTEM_LEVELS.len() - 1];
    };
    let (under, a) = (SYSTEM_LUX[at - 1] as f32, SYSTEM_LEVELS[at]);
    let part = ((lux - under) / (SYSTEM_LUX[at] as f32 - under)).clamp(0.0, 1.0);
    (SYSTEM_LEVELS[at - 1] + (a - SYSTEM_LEVELS[at - 1]) * part).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_the_systems_own() {
        let darkest = SYSTEM_LEVELS[0];
        assert!((level(f32::NAN) - darkest).abs() < 1e-6, "a light not read is the darkest the system has");
        assert!((level(-3.0) - darkest).abs() < 1e-6, "and no darker than in the dark");
        assert_eq!(level(1e9), SYSTEM_LEVELS[SYSTEM_LEVELS.len() - 1], "and no brighter than the mode it leaves for the sun");
        assert!((level(8.0) - 0.014772311).abs() < 1e-6, "a lit room at night");
    }

    #[test]
    fn the_curve_never_falls_as_the_light_grows() {
        let mut last = 0.0;
        for lux in 0..1000 {
            let now = level(lux as f32);
            assert!(now >= last, "the light at {lux} lux is no darker than the one before: {now} after {last}");
            last = now;
        }
    }
}
