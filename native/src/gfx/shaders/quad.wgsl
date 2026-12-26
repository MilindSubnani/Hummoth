// every flat thing on screen, rounded rects, borders, gradients, images and glyphs, one instanced quad each so draw order holds

struct View {
    origin: vec2<f32>,
    size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Quad {
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) color2: vec4<f32>,
    @location(4) grad: vec4<f32>,
    @location(5) uv: vec4<f32>,
    @location(6) clip: vec4<f32>,
    @location(7) params: vec4<f32>,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) radii: vec4<f32>,
    @location(3) @interpolate(flat) color: vec4<f32>,
    @location(4) @interpolate(flat) color2: vec4<f32>,
    @location(5) @interpolate(flat) grad: vec4<f32>,
    @location(6) @interpolate(flat) uv: vec4<f32>,
    @location(7) @interpolate(flat) clip: vec4<f32>,
    @location(8) @interpolate(flat) params: vec4<f32>,
};

const KIND_SOLID: f32 = 0.0;
const KIND_LINEAR: f32 = 1.0;
const KIND_RADIAL: f32 = 2.0;
const KIND_RADIAL_EASED: f32 = 3.0;
const KIND_IMAGE: f32 = 4.0;
const KIND_GLYPH: f32 = 5.0;
const KIND_COLOR_GLYPH: f32 = 6.0;
// a glyph whose colour runs from color to color2 across grad, the lyrics' karaoke sweep
const KIND_GLYPH_SWEEP: f32 = 7.0;
// an image faded in along up to two ramps (grad and color2 each hold a from and a to point), the hero's haze and wipe without a layer
const KIND_IMAGE_RAMP: f32 = 8.0;
// part of a ring with round ends, grad being radius, middle angle, half its angle and half its width, and uv its centre
const KIND_ARC: f32 = 9.0;
// a plucked string, grad being where it's drawn from and to, its pull and half its width, uv its wave and color2 its left end, held point, bend and height
const KIND_STRING: f32 = 10.0;
// a strand between two points, grad being its ends, uv how far it bows, how high, how many and how far along its ripples are, and color2 half its width, the stretch of it that's drawn and how much it glows
const KIND_STRAND: f32 = 11.0;

@vertex
fn vs(@builtin(vertex_index) vi: u32, q: Quad) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let kind = q.params.x;
    let rounded = max(max(q.radii.x, q.radii.y), max(q.radii.z, q.radii.w)) > 0.0;
    let needs_sdf = rounded || q.params.y > 0.0 || q.params.w > 0.0;
    // only shapes with soft edges or rounded corners need padding, plain rects and glyphs stay tight
    let pad = select(0.0, 1.0 + q.params.w, (kind < KIND_IMAGE && needs_sdf) || (kind == KIND_IMAGE && rounded));
    let center = q.rect.xy + q.rect.zw * 0.5;
    var extent = q.rect.zw * 0.5 + vec2(pad);
    if (kind == KIND_IMAGE && q.grad.x != 0.0) {
        let ca = abs(cos(q.grad.x));
        let sa = abs(sin(q.grad.x));
        extent = extent * ca + extent.yx * sa + vec2(1.0);
    }
    var lo = max(center - extent, q.clip.xy);
    var hi = min(center + extent, q.clip.zw);
    hi = max(hi, lo);
    let p = mix(lo, hi, corner);
    var out: VOut;
    out.pos = vec4<f32>((p - view.origin) / view.size * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    out.p = p;
    out.rect = q.rect;
    out.radii = q.radii;
    out.color = q.color;
    out.color2 = q.color2;
    out.grad = q.grad;
    out.uv = q.uv;
    out.clip = q.clip;
    out.params = q.params;
    return out;
}

// distance to a box with its own radius per corner (tl, tr, br, bl), y grows down
fn sd_round_box(p: vec2<f32>, half: vec2<f32>, r4: vec4<f32>) -> f32 {
    let side = select(r4.xw, r4.yz, p.x > 0.0);
    let r = min(select(side.x, side.y, p.y > 0.0), min(half.x, half.y));
    let q = abs(p) - half + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

// 0 at a ramp's from point and 1 at its to point, eased, and a ramp with both points together isn't there
fn ramp(p: vec2<f32>, g: vec4<f32>) -> f32 {
    let d = g.zw - g.xy;
    let dd = dot(d, d);
    if (dd < 1e-3) {
        return 1.0;
    }
    let t = clamp(dot(p - g.xy, d) / dd, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// how high the string is at x: ripples up to the held point, and the bend a finger puts in it there
fn string_y(x: f32, uv: vec4<f32>, shape: vec4<f32>, pull: f32) -> f32 {
    let along = clamp((x - shape.x) / max(shape.y - shape.x, 1.0), 0.0, 1.0);
    let ripple = select(0.0, sin((x - shape.x) * uv.z - uv.y) * uv.x * sin(along * 3.14159265), x < shape.y);
    let b = (x - shape.y) / max(shape.z, 1.0);
    return shape.w + ripple + pull * exp(-b * b);
}

fn strand_y(u: f32, ends: vec4<f32>, uv: vec4<f32>) -> f32 {
    return mix(ends.y, ends.w, u) + sin(clamp(u, 0.0, 1.0) * 3.14159265) * (uv.x + uv.y * sin(u * uv.z - uv.w));
}

// interleaved gradient noise, smoother than a sin hash and it skips a sin() per pixel
fn dither(p: vec2<f32>) -> f32 {
    let n = fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
    return (n - 0.5) / 255.0;
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    let kind = in.params.x;
    let border = in.params.y;
    let feather = in.params.w;
    var picture = in.p - in.rect.xy;
    var image_alpha = 1.0;
    if (kind == KIND_IMAGE && in.grad.x != 0.0) {
        let ca = cos(in.grad.x);
        let sa = sin(in.grad.x);
        let half = in.rect.zw * 0.5;
        let p = picture - half;
        let uv = vec2(p.x * ca + p.y * sa, p.y * ca - p.x * sa);
        let edge = half - abs(uv);
        image_alpha = clamp(min(edge.x, edge.y) + 0.5, 0.0, 1.0);
        picture = uv + half;
    }
    let local = picture / max(in.rect.zw, vec2(1e-4));

    var color = in.color;
    if (kind == KIND_LINEAR) {
        let d = in.grad.zw - in.grad.xy;
        let t = clamp(dot(in.p - in.grad.xy, d) / max(dot(d, d), 1e-4), 0.0, 1.0);
        color = mix(in.color, in.color2, t) + vec4(dither(in.p));
    } else if (kind == KIND_RADIAL || kind == KIND_RADIAL_EASED) {
        var t = clamp(length((in.p - in.grad.xy) / max(in.grad.zw, vec2(1e-4))), 0.0, 1.0);
        if (kind == KIND_RADIAL_EASED) {
            // the falloff home's top glow uses, so the wash never ends on a visible line
            let rest = 1.0 - t;
            t = 1.0 - rest * rest * (3.0 - 2.0 * rest);
        }
        color = mix(in.color, in.color2, t) + vec4(dither(in.p));
    } else if (kind == KIND_IMAGE || kind == KIND_COLOR_GLYPH) {
        let uv = mix(in.uv.xy, in.uv.zw, clamp(local, vec2(0.0), vec2(1.0)));
        color = textureSampleLevel(tex, samp, uv, 0.0) * in.color.a * image_alpha;
    } else if (kind == KIND_GLYPH) {
        let uv = mix(in.uv.xy, in.uv.zw, clamp(local, vec2(0.0), vec2(1.0)));
        color = in.color * textureSampleLevel(tex, samp, uv, 0.0).r;
    } else if (kind == KIND_IMAGE_RAMP) {
        let uv = mix(in.uv.xy, in.uv.zw, clamp(local, vec2(0.0), vec2(1.0)));
        color = textureSampleLevel(tex, samp, uv, 0.0) * in.color.a * ramp(in.p, in.grad) * ramp(in.p, in.color2);
    } else if (kind == KIND_ARC) {
        let ca = cos(in.grad.y);
        let sa = sin(in.grad.y);
        let v = in.p - in.uv.xy;
        let q = vec2(v.x * ca + v.y * sa, abs(v.y * ca - v.x * sa));
        let tip = vec2(cos(in.grad.z), sin(in.grad.z));
        let inside = tip.y * q.x - tip.x * q.y > 0.0;
        let d = select(length(q - tip * in.grad.x), abs(length(q) - in.grad.x), inside) - in.grad.w;
        color = in.color * clamp(0.5 - d, 0.0, 1.0);
    } else if (kind == KIND_STRING) {
        let x = clamp(in.p.x, in.grad.x, in.grad.y);
        let slope = string_y(x + 0.5, in.uv, in.color2, in.grad.z) - string_y(x - 0.5, in.uv, in.color2, in.grad.z);
        let dy = (in.p.y - string_y(x, in.uv, in.color2, in.grad.z)) / sqrt(1.0 + slope * slope);
        let d = length(vec2(in.p.x - x, dy)) - in.grad.w;
        color = in.color * clamp(0.5 - d, 0.0, 1.0);
    } else if (kind == KIND_STRAND) {
        var d = 0.0;
        if (in.uv.x == 0.0 && in.uv.y == 0.0) {
            // straight, so it can be measured exactly however steep it is
            let along = in.grad.zw - in.grad.xy;
            let t = clamp(dot(in.p - in.grad.xy, along) / max(dot(along, along), 1e-4), in.color2.y, in.color2.z);
            d = length(in.p - in.grad.xy - along * t);
        } else {
            let wide = max(in.grad.z - in.grad.x, 1.0);
            let u = clamp((in.p.x - in.grad.x) / wide, in.color2.y, in.color2.z);
            let slope = strand_y(u + 0.5 / wide, in.grad, in.uv) - strand_y(u - 0.5 / wide, in.grad, in.uv);
            d = length(vec2(in.p.x - in.grad.x - u * wide, (in.p.y - strand_y(u, in.grad, in.uv)) / sqrt(1.0 + slope * slope)));
        }
        let glow = 1.0 - smoothstep(0.0, 7.0 * max(in.color2.x, 0.5), d);
        color = in.color * max(clamp(in.color2.x + 0.5 - d, 0.0, 1.0), in.color2.w * glow * glow);
    } else if (kind == KIND_GLYPH_SWEEP) {
        let uv = mix(in.uv.xy, in.uv.zw, clamp(local, vec2(0.0), vec2(1.0)));
        let d = in.grad.zw - in.grad.xy;
        let t = clamp(dot(in.p - in.grad.xy, d) / max(dot(d, d), 1e-4), 0.0, 1.0);
        color = mix(in.color, in.color2, t) * textureSampleLevel(tex, samp, uv, 0.0).r;
    }

    var coverage = 1.0;
    let rounded = max(max(in.radii.x, in.radii.y), max(in.radii.z, in.radii.w)) > 0.0;
    if (rounded || (kind < KIND_IMAGE && (border > 0.0 || feather > 0.0))) {
        let center = in.rect.xy + in.rect.zw * 0.5;
        var d = sd_round_box(in.p - center, in.rect.zw * 0.5, in.radii);
        if (border > 0.0) {
            d = abs(d + border * 0.5) - border * 0.5;
        }
        if (feather > 0.0) {
            coverage = 1.0 - smoothstep(-feather, feather, d);
        } else {
            coverage = clamp(0.5 - d, 0.0, 1.0);
        }
    }

    // rectangular clips are already clamped in the vertex shader, so only rounded clips need an sdf
    if (in.params.z > 0.0) {
        let clip_center = (in.clip.xy + in.clip.zw) * 0.5;
        let clip_half = (in.clip.zw - in.clip.xy) * 0.5;
        let dc = sd_round_box(in.p - clip_center, clip_half, vec4(in.params.z));
        coverage *= clamp(0.5 - dc, 0.0, 1.0);
    }

    return clamp(color, vec4(0.0), vec4(1.0)) * coverage;
}
