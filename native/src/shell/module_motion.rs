use super::module_theme::number;
use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub opacity: f32,
    pub rotation: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0, opacity: 1.0, rotation: 0.0 }
    }
}

impl Pose {
    fn from(value: &Value) -> Self {
        Self {
            x: number(&value["x"]).unwrap_or(0.0).clamp(-160.0, 160.0),
            y: number(&value["y"]).unwrap_or(0.0).clamp(-160.0, 160.0),
            scale: number(&value["scale"]).unwrap_or(1.0).clamp(0.05, 3.0),
            opacity: number(&value["opacity"]).unwrap_or(1.0).clamp(0.0, 1.0),
            rotation: number(&value["rotate"]).unwrap_or(0.0).to_radians(),
        }
    }

    fn between(self, next: Self, time: f32) -> Self {
        let mix = |a, b| a + (b - a) * time;
        Self { x: mix(self.x, next.x), y: mix(self.y, next.y), scale: mix(self.scale, next.scale), opacity: mix(self.opacity, next.opacity), rotation: mix(self.rotation, next.rotation) }
    }

    pub fn combine(self, next: Self) -> Self {
        Self { x: self.x + next.x, y: self.y + next.y, scale: self.scale * next.scale, opacity: self.opacity * next.opacity, rotation: self.rotation + next.rotation }
    }
}

fn keyframe(definition: &Value, t: f32) -> Pose {
    if definition.get("from").is_some() || definition.get("to").is_some() {
        return Pose::from(&definition["from"]).between(Pose::from(&definition["to"]), t);
    }
    let mut before = (0.0, Pose::default());
    let mut after = (1.0, Pose::default());
    let mut stop = |at: f32, value: &Value| {
        if (before.0..=t).contains(&at) {
            before = (at, Pose::from(value));
        }
        if (t..=after.0).contains(&at) {
            after = (at, Pose::from(value));
        }
    };
    if let Some(map) = definition.as_object() {
        for (point, event) in map {
            if let Some(at) = point.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()) {
                stop(at * 0.01, event);
            }
        }
    }
    if let Some(list) = definition.as_array() {
        for event in list {
            if let Some(at) = number(&event["at"]) {
                stop(at, event);
            }
        }
    }
    if after.0 <= before.0 {
        before.1
    } else {
        before.1.between(after.1, (t - before.0) / (after.0 - before.0))
    }
}

fn definition<'a>(spec: &'a Value, keyframes: &'a Value) -> Option<&'a Value> {
    let source = spec.get("keyframes").unwrap_or(spec);
    if source.is_array() {
        Some(source)
    } else {
        keyframes.get(source.as_str()?)
    }
}

fn timing(spec: &Value) -> (f32, f32) {
    let duration = number(&spec["duration"]).unwrap_or(420.0).clamp(40.0, 4000.0) / 1000.0;
    let delay = number(&spec["delay"]).unwrap_or(0.0).clamp(0.0, 2000.0) / 1000.0;
    (duration, delay)
}

pub(super) fn end_time(spec: &Value) -> f32 {
    let (duration, delay) = timing(spec);
    duration + delay
}

pub(super) fn transition(spec: &Value, keyframes: &Value, elapsed: f32) -> Pose {
    if spec.is_null() {
        return Pose::default();
    }
    let (seconds, delay) = timing(spec);
    let t = ((elapsed - delay) / seconds).clamp(0.0, 1.0);
    if t >= 1.0 {
        return Pose::default();
    }
    if let Some(frames) = definition(spec, keyframes) {
        let eased = match spec["easing"].as_str() {
            Some("easeOut") => 1.0 - (1.0 - t).powi(3),
            Some("smooth" | "easeInOut") => t * t * (3.0 - 2.0 * t),
            Some("back") => t + 0.16 * (std::f32::consts::PI * t).sin(),
            _ => t,
        };
        return keyframe(frames, eased.clamp(0.0, 1.0));
    }
    let t = 1.0 - (1.0 - t).powi(3);
    match spec["type"].as_str() {
        Some("fade") => Pose { opacity: t, ..Pose::default() },
        Some("rise") => Pose { y: 20.0 * (1.0 - t), opacity: t, ..Pose::default() },
        Some("zoom") => Pose { scale: 0.88 + 0.12 * t, opacity: t, ..Pose::default() },
        _ => Pose::default(),
    }
}

pub(super) fn looping(spec: &Value, keyframes: &Value, time: f32, audio: [f32; 4]) -> Pose {
    if let Some(list) = spec.as_array() {
        return list.iter().fold(Pose::default(), |pose, spec| pose.combine(looping(spec, keyframes, time, audio)));
    }
    let speed = number(&spec["speed"]).unwrap_or(0.5).clamp(0.0, 8.0);
    let amount = number(&spec["amount"]).unwrap_or(1.0).clamp(0.0, 3.0);
    let phase = time * speed * std::f32::consts::TAU;
    let wave = phase.sin();
    if let Some(frames) = definition(spec, keyframes) {
        let clock = match spec["clock"].as_str() {
            Some("bass") => audio[0],
            Some("mid") => audio[1],
            Some("treble") => audio[2],
            Some("level") => audio[3],
            _ => wave * 0.5 + 0.5,
        };
        return keyframe(frames, clock);
    }
    match spec.as_str().or_else(|| spec["type"].as_str()) {
        Some("drift") => Pose { x: 10.0 * wave * amount, y: 7.0 * (phase * 0.67).cos() * amount, scale: 1.05, ..Pose::default() },
        Some("float") => Pose { x: 4.0 * wave * amount, y: 9.0 * wave * amount, ..Pose::default() },
        Some("sway") => Pose { rotation: wave * 0.1 * amount, ..Pose::default() },
        Some("spin") => Pose { rotation: phase.rem_euclid(std::f32::consts::TAU), ..Pose::default() },
        Some("pulse") => Pose { opacity: 1.0 - (0.5 - 0.5 * wave) * (amount * 0.65).min(0.8), scale: 1.0 + 0.04 * wave * amount, ..Pose::default() },
        Some("beat") => Pose { scale: 1.0 + 0.12 * audio[0] * amount, ..Pose::default() },
        _ => Pose::default(),
    }
}

pub(super) fn find<'a>(node: &'a Value, matches: &impl Fn(&Value) -> bool) -> Option<&'a Value> {
    if matches(node) {
        return Some(node);
    }
    node["blocks"].as_array()?.iter().find_map(|child| find(child, matches))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn desktop_transitions_honor_percentages_and_return_to_rest() {
        let frames = json!({"tap":{"0%":{"scale":0.8},"50%":{"scale":1.2},"100%":{"scale":1.0}}});
        let spec = json!({"keyframes":"tap","duration":400,"delay":100});
        assert_eq!(transition(&spec, &frames, 0.0).scale, 0.8);
        assert!((transition(&spec, &frames, 0.3).scale - 1.2).abs() < 0.0001);
        assert_eq!(transition(&spec, &frames, 0.6).scale, 1.0);
    }

    #[test]
    fn looping_motion_combines_layers_and_audio_clocks() {
        let frames = json!({"bob":{"from":{"y":-4},"to":{"y":4}}});
        let spec = json!([{"keyframes":"bob","clock":"bass"},{"type":"beat","amount":1}]);
        let quiet = looping(&spec, &frames, 0.0, [0.0; 4]);
        let beat = looping(&spec, &frames, 0.0, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(quiet.y, -4.0);
        assert_eq!(beat.y, 4.0);
        assert!(beat.scale > quiet.scale);
    }
}
