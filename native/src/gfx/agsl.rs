// turns agsl (what the phone app and its modules write) into vulkan glsl for naga, the same way the phone's gles fallback does

pub(crate) const MAX_INPUTS: usize = 4;

// builtins come first in the uniform block, runtime_vs.wgsl reads the first three and the renderer fills them all
pub(crate) const BUILTIN_BYTES: usize = 16 * (3 + 3 * MAX_INPUTS);

pub(crate) struct Transpiled {
    pub glsl: String,
    pub inputs: Vec<String>,
}

// agsl's vector, matrix and half names, written the glsl way
const TYPE_MAP: &[(&str, &str)] = &[
    ("float2", "vec2"),
    ("float3", "vec3"),
    ("float4", "vec4"),
    ("half", "float"),
    ("half2", "vec2"),
    ("half3", "vec3"),
    ("half4", "vec4"),
    ("int2", "ivec2"),
    ("int3", "ivec3"),
    ("int4", "ivec4"),
    ("uint2", "uvec2"),
    ("uint3", "uvec3"),
    ("uint4", "uvec4"),
    ("bool2", "bvec2"),
    ("bool3", "bvec3"),
    ("bool4", "bvec4"),
    ("short", "int"),
    ("ushort", "uint"),
    ("float2x2", "mat2"),
    ("half2x2", "mat2"),
    ("float3x3", "mat3"),
    ("half3x3", "mat3"),
    ("float4x4", "mat4"),
    ("half4x4", "mat4"),
    ("sk_FragCoord", "_agsl_frag_coord"),
];

pub(crate) fn transpile(source: &str) -> Result<Transpiled, String> {
    transpile_with_alpha(source, false)
}

pub(crate) fn transpile_with_alpha(source: &str, straight_alpha: bool) -> Result<Transpiled, String> {
    let clean = strip_comments(source);
    let (body, decls) = pull_uniforms(&clean);

    let mut inputs = Vec::new();
    let mut block = String::new();
    for d in &decls {
        if d.ty == "shader" {
            inputs.extend(d.names.iter().map(|n| n.0.clone()));
            continue;
        }
        let ty = map_tokens(&d.ty);
        for (name, array) in &d.names {
            block.push_str(&format!("    {ty} {name}{array};\n"));
        }
    }
    if inputs.len() > MAX_INPUTS {
        return Err(format!("This shader reads {} inputs, but at most {MAX_INPUTS} are supported.", inputs.len()));
    }

    let mut body = map_tokens(&body);
    for (i, input) in inputs.iter().enumerate() {
        body = rewrite_eval(&body, input, &format!("_agsl_eval_{i}"));
    }
    let (body, takes_coord) = rename_main(&body).ok_or("This shader has no `half4 main(float2 coord)` to run.")?;

    let mut glsl = String::with_capacity(body.len() + 2048);
    glsl.push_str("#version 450\n");
    glsl.push_str("layout(set = 0, binding = 0) uniform _AgslBlock {\n");
    glsl.push_str("    vec4 _agsl_dst;\n    vec4 _agsl_view;\n    vec4 _agsl_local;\n");
    glsl.push_str(&format!("    vec4 _agsl_map[{MAX_INPUTS}];\n    vec4 _agsl_size[{MAX_INPUTS}];\n    vec4 _agsl_mode[{MAX_INPUTS}];\n"));
    glsl.push_str(&block);
    glsl.push_str("};\n");
    glsl.push_str("layout(set = 1, binding = 0) uniform sampler _agsl_sampler;\n");
    for i in 0..inputs.len() {
        glsl.push_str(&format!("layout(set = 1, binding = {}) uniform texture2D _agsl_tex{i};\n", i + 1));
    }
    glsl.push_str("layout(location = 0) in vec2 _agsl_p;\nlayout(location = 0) out vec4 _agsl_out;\nvec2 _agsl_frag_coord;\n");
    push_helpers(&mut glsl, &body);
    for i in 0..inputs.len() {
        // map scales and moves shader pixels into texture pixels like a local matrix on android, size is the texture then the part with picture in it, and mode.x says whether outside is clear
        glsl.push_str(&format!(
            "vec4 _agsl_eval_{i}(vec2 p) {{\n\
             \x20   vec4 m = _agsl_map[{i}];\n\
             \x20   vec4 s = _agsl_size[{i}];\n\
             \x20   vec2 q = p * m.xy + m.zw;\n\
             \x20   if (_agsl_mode[{i}].x > 0.5 && (q.x < 0.0 || q.y < 0.0 || q.x > s.z || q.y > s.w)) {{ return vec4(0.0); }}\n\
             \x20   q = clamp(q, vec2(0.5), max(s.zw - vec2(0.5), vec2(0.5)));\n\
             \x20   return textureLod(sampler2D(_agsl_tex{i}, _agsl_sampler), q / s.xy, 0.0);\n\
             }}\n"
        ));
    }
    glsl.push_str(&body);
    glsl.push_str("\nvoid main() {\n    _agsl_frag_coord = _agsl_p;\n");
    glsl.push_str(if takes_coord { "    _agsl_out = _agsl_main(_agsl_p);\n" } else { "    _agsl_out = _agsl_main();\n" });
    // The compositor expects premultiplied RGB even from modules using straight colors.
    if straight_alpha {
        glsl.push_str("    _agsl_out.rgb *= _agsl_out.a;\n");
    }
    glsl.push_str("}\n");
    Ok(Transpiled { glsl, inputs })
}

struct UniformDecl {
    ty: String,
    names: Vec<(String, String)>,
}

// blanks comments out but keeps their line breaks, so compiler errors still point near the right line
fn strip_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                i += 1;
            }
            i += 2;
        } else {
            let ch = source[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

// takes every uniform declaration (layout(color) ones too) out of the code, leaving blank space with the same line breaks
fn pull_uniforms(code: &str) -> (String, Vec<UniformDecl>) {
    let mut out = String::with_capacity(code.len());
    let mut decls = Vec::new();
    let mut rest = code;
    while let Some(at) = find_word(rest, "uniform") {
        let end = match rest[at..].find(';') {
            Some(e) => at + e + 1,
            None => break,
        };
        // a layout(color) right before it belongs to this declaration too
        let before = &rest[..at];
        let trimmed = before.trim_end();
        let keep = trimmed
            .strip_suffix(')')
            .and_then(|t| t.trim_end().strip_suffix("color"))
            .and_then(|t| t.trim_end().strip_suffix('('))
            .and_then(|t| t.trim_end().strip_suffix("layout"))
            .unwrap_or(before);
        out.push_str(keep);
        blank_into(&mut out, &rest[keep.len()..end]);
        if let Some(decl) = parse_uniform(&rest[at + "uniform".len()..end - 1]) {
            decls.push(decl);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    (out, decls)
}

fn parse_uniform(text: &str) -> Option<UniformDecl> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_whitespace())?;
    let ty = text[..split].trim().to_string();
    let names = text[split..]
        .split(',')
        .filter_map(|part| {
            let part = part.trim();
            let (name, array) = match part.find('[') {
                Some(b) => (part[..b].trim(), part[b..].trim()),
                None => (part, ""),
            };
            (!name.is_empty()).then(|| (name.to_string(), array.to_string()))
        })
        .collect::<Vec<_>>();
    Some(UniformDecl { ty, names })
}

fn blank_into(out: &mut String, removed: &str) {
    out.extend(removed.chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
}

// the byte index of word standing on its own, not as part of a longer name
fn find_word(code: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = code[from..].find(word) {
        let at = from + i;
        let before_ok = at == 0 || !is_ident(code.as_bytes()[at - 1]);
        let after = at + word.len();
        let after_ok = after >= code.len() || !is_ident(code.as_bytes()[after]);
        if before_ok && after_ok {
            return Some(at);
        }
        from = after;
    }
    None
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// swaps whole agsl names for glsl ones, leaving swizzles and longer names alone
fn map_tokens(code: &str) -> String {
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len() + 64);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && is_ident(bytes[i]) {
                i += 1;
            }
            let token = &code[start..i];
            let after_dot = start > 0 && bytes[start - 1] == b'.';
            let mapped = if after_dot { None } else { TYPE_MAP.iter().find(|(from, _)| *from == token).map(|(_, to)| *to) };
            out.push_str(mapped.unwrap_or(token));
        } else {
            let ch = code[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

// name.eval(a) becomes func(a) and name.eval(x, y) becomes func(vec2(x, y)), keeping nested brackets intact
fn rewrite_eval(code: &str, input: &str, func: &str) -> String {
    let mut out = String::with_capacity(code.len() + 64);
    let mut rest = code;
    loop {
        let Some(at) = find_word(rest, input) else { break };
        let after = rest[at + input.len()..].trim_start();
        let Some(after_dot) = after.strip_prefix('.') else {
            out.push_str(&rest[..at + input.len()]);
            rest = &rest[at + input.len()..];
            continue;
        };
        let after_eval = after_dot.trim_start();
        let Some(args_start) = after_eval.strip_prefix("eval").map(str::trim_start).and_then(|s| s.strip_prefix('(')) else {
            out.push_str(&rest[..at + input.len()]);
            rest = &rest[at + input.len()..];
            continue;
        };
        let Some((args, tail)) = split_balanced(args_start) else {
            // unbalanced brackets are left alone so the compiler reports the real mistake
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        let args = rewrite_eval(args, input, func);
        match top_level_comma(&args) {
            Some(c) => out.push_str(&format!("{func}(vec2({}, {}))", &args[..c], &args[c + 1..])),
            None => out.push_str(&format!("{func}({args})")),
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

// splits the text after an open bracket into the bracket's contents and what follows the closing bracket
fn split_balanced(s: &str) -> Option<(&str, &str)> {
    let mut depth = 1;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[..i], &s[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn top_level_comma(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

// finds vec4 main(...) (already mapped from half4 or float4), renames it, and says whether it takes the coordinate
fn rename_main(code: &str) -> Option<(String, bool)> {
    let mut from = 0;
    while let Some(i) = find_word(&code[from..], "main") {
        let at = from + i;
        let before = code[..at].trim_end();
        let after = code[at + 4..].trim_start();
        if before.ends_with("vec4") && after.starts_with('(') {
            let (args, _) = split_balanced(&after[1..])?;
            let args = args.trim();
            let takes_coord = !(args.is_empty() || args == "void");
            let mut out = String::with_capacity(code.len() + 8);
            out.push_str(&code[..at]);
            out.push_str("_agsl_main");
            out.push_str(&code[at + 4..]);
            return Some((out, takes_coord));
        }
        from = at + 4;
    }
    None
}

// android's preamble helpers, added only when the shader uses one and doesn't bring its own
fn push_helpers(glsl: &mut String, body: &str) {
    let defines = |name: &str| ["float", "vec2", "vec3", "vec4"].iter().any(|t| body.contains(&format!("{t} {name}(")));
    if find_word(body, "saturate").is_some() && !defines("saturate") {
        for t in ["float", "vec2", "vec3", "vec4"] {
            glsl.push_str(&format!("{t} saturate({t} x) {{ return clamp(x, {t}(0.0), {t}(1.0)); }}\n"));
        }
    }
    if find_word(body, "unpremul").is_some() && !defines("unpremul") {
        glsl.push_str("vec4 unpremul(vec4 c) { return vec4(c.rgb / max(c.a, 0.0001), c.a); }\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_uniforms_into_the_block() {
        let t = transpile("uniform float2 size;\nlayout(color) uniform half4 tint;\nuniform float4 grid[16];\nhalf4 main(float2 p) { return tint; }").unwrap();
        assert!(t.glsl.contains("    vec2 size;\n"));
        assert!(t.glsl.contains("    vec4 tint;\n"));
        assert!(t.glsl.contains("    vec4 grid[16];\n"));
        assert!(!t.glsl.contains("layout(color)"));
        assert!(t.glsl.contains("vec4 _agsl_main(vec2 p)"));
    }

    #[test]
    fn rewrites_nested_evals() {
        let t = transpile("uniform shader content;\nhalf4 main(float2 p) { return content.eval(p + content.eval(p).xy * (1.0 + 2.0)); }").unwrap();
        assert_eq!(t.inputs, vec!["content".to_string()]);
        assert!(t.glsl.contains("_agsl_eval_0(p + _agsl_eval_0(p).xy * (1.0 + 2.0))"));
        let two = transpile("uniform shader img;\nhalf4 main(float2 p) { return img.eval(p.x, p.y); }").unwrap();
        assert!(two.glsl.contains("_agsl_eval_0(vec2(p.x,  p.y))"));
    }

    #[test]
    fn leaves_swizzles_and_longer_names_alone() {
        assert_eq!(map_tokens("half4 c = x.half; float2 myfloat2;"), "vec4 c = x.half; vec2 myfloat2;");
    }

    #[test]
    fn needs_a_main() {
        assert!(transpile("uniform float t;").is_err());
    }
}
