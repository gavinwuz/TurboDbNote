use image::{DynamicImage, GrayImage};

use super::QrFormat;

#[derive(Clone, Copy)]
struct Component {
    x: f64,
    y: f64,
    radius: f64,
    fill: f64,
}

impl Component {
    fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

pub(super) fn detect(
    image: &DynamicImage,
    wanted: Option<QrFormat>,
) -> Option<(QrFormat, Option<String>)> {
    let longest = image.width().max(image.height());
    let gray = image.to_luma8();
    let reduced = (longest > 384).then(|| {
        image::imageops::thumbnail(
            &gray,
            (gray.width() * 384 / longest).max(1),
            (gray.height() * 384 / longest).max(1),
        )
    });
    let first = detect_gray(reduced.as_ref().unwrap_or(&gray), wanted);
    if first
        .as_ref()
        .is_some_and(|(format, text)| *format == QrFormat::Douyin || text.is_some())
        || wanted == Some(QrFormat::Douyin)
    {
        return first;
    }
    // Screen grabs can resample a small code or include a large quiet border.
    // Retry at native resolution when bounded, or enlarge small grabs for sampling.
    let retry = if longest <= 384 {
        let enlarged = image::imageops::resize(
            &gray,
            gray.width() * 2,
            gray.height() * 2,
            image::imageops::FilterType::Triangle,
        );
        detect_gray(&enlarged, Some(QrFormat::WeChat))
    } else if longest <= 768 {
        detect_gray(&gray, Some(QrFormat::WeChat))
    } else {
        None
    };
    if retry.as_ref().is_some_and(|(_, text)| text.is_some()) {
        retry
    } else {
        first.or(retry)
    }
}

fn detect_gray(gray: &GrayImage, wanted: Option<QrFormat>) -> Option<(QrFormat, Option<String>)> {
    let side = f64::from(gray.width().min(gray.height()));
    if side < 48. {
        return None;
    }
    let mut candidate = None;
    let mut decode_attempts = 0;
    for threshold in [96, 176, 128] {
        let components = components(gray, threshold);
        let mut rings: Vec<_> = components
            .iter()
            .copied()
            .filter(|outer| {
                outer.radius >= 2.5
                    && outer.fill < 0.80
                    && components.iter().any(|inner| {
                        inner.radius < outer.radius * 0.75
                            && inner.radius > outer.radius * 0.12
                            && outer.distance(*inner) < outer.radius * 0.35
                    })
            })
            .collect();
        rings.sort_by(|a, b| b.radius.total_cmp(&a.radius));
        rings.truncate(20);
        for (i, corner) in rings.iter().enumerate() {
            for (j, left) in rings.iter().enumerate().filter(|(j, _)| *j != i) {
                for right in rings.iter().skip(j + 1) {
                    let a = corner.distance(*left);
                    let b = corner.distance(*right);
                    let diagonal = left.distance(*right);
                    let min_radius = corner.radius.min(left.radius).min(right.radius);
                    let max_radius = corner.radius.max(left.radius).max(right.radius);
                    if a.min(b) < 30.
                        || max_radius > min_radius * 1.45
                        || !(0.80..=1.25).contains(&(a / b))
                        || (a * a + b * b - diagonal * diagonal).abs() > diagonal.powi(2) * 0.20
                    {
                        continue;
                    }
                    let center = ((left.x + right.x) / 2., (left.y + right.y) / 2.);
                    if let Some(format) = polar_pattern(gray, threshold, center, diagonal / 2.)
                        && wanted.is_none_or(|wanted| wanted == format)
                    {
                        if format != QrFormat::WeChat {
                            return Some((format, None));
                        }
                        candidate = Some((format, None));
                        if decode_attempts < 4 {
                            decode_attempts += 1;
                            let angle = (corner.y - center.1).atan2(corner.x - center.0)
                                - 5. * std::f64::consts::FRAC_PI_4;
                            if let Some(text) =
                                super::wechat_code::decode(gray, center, diagonal / 2., angle)
                            {
                                return Some((format, Some(text)));
                            }
                        }
                    }
                }
            }
        }
    }
    candidate
}

fn components(gray: &GrayImage, threshold: u8) -> Vec<Component> {
    let width = gray.width() as usize;
    let height = gray.height() as usize;
    let max_diameter = (width.min(height) * 15) / 100;
    let mut dark: Vec<_> = gray
        .as_raw()
        .iter()
        .map(|&pixel| pixel < threshold)
        .collect();
    let mut found = Vec::new();
    let mut queue = Vec::new();
    for root in 0..dark.len() {
        if !std::mem::take(&mut dark[root]) {
            continue;
        }
        queue.clear();
        queue.push(root);
        let (mut x0, mut x1, mut y0, mut y1) = (width, 0, height, 0);
        let mut next = 0;
        while let Some(&index) = queue.get(next) {
            next += 1;
            let (x, y) = (index % width, index / width);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            for neighbor in [
                (x > 0).then(|| index - 1),
                (x + 1 < width).then_some(index + 1),
                (y > 0).then(|| index - width),
                (y + 1 < height).then_some(index + width),
            ]
            .into_iter()
            .flatten()
            {
                if std::mem::take(&mut dark[neighbor]) {
                    queue.push(neighbor);
                }
            }
        }
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        let fill = queue.len() as f64 / (w * h) as f64;
        if w.min(h) >= 2
            && w.max(h) <= max_diameter
            && (0.75..=1.33).contains(&(w as f64 / h as f64))
            && fill >= 0.15
        {
            found.push(Component {
                x: (x0 + x1) as f64 / 2.,
                y: (y0 + y1) as f64 / 2.,
                radius: (w + h) as f64 / 4.,
                fill,
            });
            // Crowded images can have thousands of plausible components.
            if found.len() >= 1024 {
                break;
            }
        }
    }
    found
}

fn polar_pattern(
    gray: &GrayImage,
    threshold: u8,
    (x, y): (f64, f64),
    radius: f64,
) -> Option<QrFormat> {
    const ANGLES: usize = 180;
    let mut previous = [false; ANGLES];
    let mut dark = 0;
    let mut radial = 0;
    let mut tangential = 0;
    for ring in 0..32 {
        let distance = radius * (0.55 + f64::from(ring) * 0.018);
        let samples = std::array::from_fn::<_, ANGLES, _>(|angle| {
            let (sin, cos) = (angle as f64 * std::f64::consts::TAU / ANGLES as f64).sin_cos();
            let px = (x + distance * cos).round();
            let py = (y + distance * sin).round();
            px >= 0.
                && py >= 0.
                && gray
                    .get_pixel_checked(px as u32, py as u32)
                    .is_some_and(|pixel| pixel[0] < threshold)
        });
        for angle in 0..ANGLES {
            if samples[angle] {
                dark += 1;
                radial += usize::from(previous[angle]);
                tangential += usize::from(samples[(angle + 1) % ANGLES]);
            }
        }
        previous = samples;
    }
    if !(320..=3600).contains(&dark) {
        return None;
    }
    if radial * 100 > tangential * 100 + dark * 9 {
        Some(QrFormat::WeChat)
    } else if tangential * 100 > radial * 100 + dark * 12 {
        Some(QrFormat::Douyin)
    } else {
        None
    }
}
