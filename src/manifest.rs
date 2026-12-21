//! A small, source-marked reader for the Compose fields that establish environment provenance.
//! No YAML constructors, tag execution, alias expansion, or diagnostic snippets are used.
use std::collections::{HashMap, HashSet};
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::TScalarStyle;

// Values and paths might themselves be sensitive. Do not derive Debug on these records.
pub struct Binding {
    pub key: String,
    pub value: Option<String>,
    pub line: usize,
}
pub struct EnvFile {
    pub path: String,
    pub line: usize,
    pub required: bool,
    pub raw: bool,
}
pub struct Service {
    pub environment: Vec<Binding>,
    pub env_files: Vec<EnvFile>,
}

type ResultOf<T> = Result<T, String>;
type Input<'a> = Parser<std::str::Chars<'a>>;

fn at(line: usize, message: &'static str) -> String {
    format!("Compose YAML line {line}: {message}")
}

struct Node {
    line: usize,
    tagged: bool,
    shape: Shape,
}
enum Shape {
    Scalar(String, bool), // value, plain style
    Seq(Vec<Node>),
    Map(Vec<(Node, Node)>),
    Alias,
}

fn scan_error(e: yaml_rust2::scanner::ScanError) -> String {
    // The original scanner message may include the offending secret or a whole source line.
    at(e.marker().line(), "invalid YAML")
}
fn read_node(p: &mut Input<'_>, depth: usize, remaining: &mut usize) -> ResultOf<Node> {
    let (e, mark) = p.next_token().map_err(scan_error)?;
    let line = mark.line();
    if depth > 64 || *remaining == 0 {
        return Err(at(line, "manifest exceeds the supported complexity limit"));
    }
    *remaining -= 1;
    let (shape, tagged) = match e {
        Event::Scalar(s, style, _, tag) => (
            Shape::Scalar(s, style == TScalarStyle::Plain),
            tag.is_some(),
        ),
        Event::Alias(_) => (Shape::Alias, false),
        Event::MappingStart(_, tag) => {
            let mut nodes = Vec::new();
            while !matches!(p.peek().map_err(scan_error)?.0, Event::MappingEnd) {
                nodes.push((
                    read_node(p, depth + 1, remaining)?,
                    read_node(p, depth + 1, remaining)?,
                ));
            }
            p.next_token().map_err(scan_error)?;
            (Shape::Map(nodes), tag.is_some())
        }
        Event::SequenceStart(_, tag) => {
            let mut nodes = Vec::new();
            while !matches!(p.peek().map_err(scan_error)?.0, Event::SequenceEnd) {
                nodes.push(read_node(p, depth + 1, remaining)?);
            }
            p.next_token().map_err(scan_error)?;
            (Shape::Seq(nodes), tag.is_some())
        }
        _ => return Err(at(line, "expected a YAML node")),
    };
    Ok(Node {
        line,
        tagged,
        shape,
    })
}

impl Node {
    fn ordinary(&self) -> ResultOf<()> {
        if self.tagged || matches!(self.shape, Shape::Alias) {
            return Err(at(
                self.line,
                "tags and aliases in traced declarations are unsupported",
            ));
        }
        Ok(())
    }
    fn scalar(&self) -> ResultOf<(&str, bool)> {
        self.ordinary()?;
        match &self.shape {
            Shape::Scalar(s, plain) => Ok((s, *plain)),
            _ => Err(at(self.line, "expected a scalar")),
        }
    }
    fn string(&self) -> ResultOf<&str> {
        let (s, plain) = self.scalar()?;
        if plain
            && (is_null(s)
                || matches!(s, "true" | "True" | "TRUE" | "false" | "False" | "FALSE")
                || number_or_date(s))
        {
            return Err(at(self.line, "expected a string; quote typed YAML scalars"));
        }
        Ok(s)
    }
    fn mapping(&self) -> ResultOf<Fields<'_>> {
        self.ordinary()?;
        let Shape::Map(items) = &self.shape else {
            return Err(at(self.line, "expected a mapping"));
        };
        let mut fields = HashMap::new();
        for (k, v) in items {
            let key = k.string()?;
            if key == "<<" {
                return Err(at(k.line, "YAML merge keys are unsupported"));
            }
            if fields.insert(key, (k.line, v)).is_some() {
                return Err(at(k.line, "duplicate YAML key"));
            }
        }
        Ok(fields)
    }
}
type Fields<'a> = HashMap<&'a str, (usize, &'a Node)>;

fn valid_key(key: &str) -> bool {
    let mut chars = key.bytes();
    matches!(chars.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && chars.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn is_null(s: &str) -> bool {
    matches!(s, "" | "~" | "null" | "Null" | "NULL")
}

fn number_or_date(s: &str) -> bool {
    let candidate = s.trim_start_matches(['+', '-']);
    let digits = candidate.replace('_', "");
    let signed = s.replace('_', "");
    let looks_numeric = (!digits.is_empty()
        && (digits.as_bytes()[0].is_ascii_digit() || digits.starts_with('.'))
        && signed.parse::<f64>().is_ok())
        || [
            ("0x", 16),
            ("0X", 16),
            ("0o", 8),
            ("0O", 8),
            ("0b", 2),
            ("0B", 2),
        ]
        .iter()
        .any(|(prefix, radix)| {
            digits
                .strip_prefix(prefix)
                .is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_digit(*radix)))
        })
        || matches!(candidate.to_ascii_lowercase().as_str(), ".inf" | ".nan");
    // go-yaml can interpret an ISO date/timestamp as a time value, not a string.
    let date_like = candidate.as_bytes().get(4) == Some(&b'-')
        && candidate.as_bytes().get(7) == Some(&b'-')
        && candidate
            .as_bytes()
            .get(..4)
            .is_some_and(|v| v.iter().all(u8::is_ascii_digit));
    date_like || looks_numeric
}

fn value_of(n: &Node) -> ResultOf<Option<String>> {
    let (s, plain) = n.scalar()?;
    if plain {
        if is_null(s) {
            return Ok(None);
        }
        match s {
            "true" | "True" | "TRUE" => return Ok(Some("true".into())),
            "false" | "False" | "FALSE" => return Ok(Some("false".into())),
            _ => {}
        }
        // YAML numeric coercion (e.g. octal, exponentials, dates) is not equivalent
        // to retaining the spelling. Accept canonical integers, require quotes for
        // other number-like literals rather than attributing an inaccurate value.
        if number_or_date(s) && s.parse::<i64>().ok().is_none_or(|v| v.to_string() != s) {
            return Err(at(
                n.line,
                "quote number-like values to preserve their spelling",
            ));
        }
    }
    Ok(Some(s.to_owned()))
}

fn bindings(node: &Node) -> ResultOf<Vec<Binding>> {
    node.ordinary()?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |key: &str, value: Option<String>, line: usize| -> ResultOf<()> {
        if !valid_key(key) {
            return Err(at(line, "expected a literal environment variable name"));
        }
        if !seen.insert(key.to_owned()) {
            return Err(at(line, "duplicate environment declaration"));
        }
        out.push(Binding {
            key: key.to_owned(),
            value,
            line,
        });
        Ok(())
    };
    match &node.shape {
        Shape::Map(items) => {
            for (k, v) in items {
                let key = k.string()?;
                if key == "<<" {
                    return Err(at(k.line, "YAML merge keys are unsupported"));
                }
                push(key, value_of(v)?, k.line)?;
            }
        }
        Shape::Seq(items) => {
            for item in items {
                let s = item.string()?;
                let (key, value) = match s.split_once('=') {
                    Some((k, v)) => (k, Some(v.to_owned())),
                    None => (s, None),
                };
                push(key, value, item.line)?;
            }
        }
        _ => return Err(at(node.line, "environment must be a mapping or list")),
    }
    Ok(out)
}

fn file_ref(node: &Node) -> ResultOf<EnvFile> {
    node.ordinary()?;
    let (path_node, required, raw) = match &node.shape {
        Shape::Scalar(_, _) => (node, true, false),
        Shape::Map(_) => {
            let fields = node.mapping()?;
            if fields
                .keys()
                .any(|k| !matches!(*k, "path" | "format" | "required"))
            {
                return Err(at(node.line, "unsupported env_file attribute"));
            }
            let (_, path) = fields
                .get("path")
                .ok_or_else(|| at(node.line, "env_file entry has no path"))?;
            let mut required = true;
            if let Some((_, n)) = fields.get("required") {
                required = match n.scalar()? {
                    ("true" | "True" | "TRUE", true) => true,
                    ("false" | "False" | "FALSE", true) => false,
                    _ => return Err(at(n.line, "env_file.required must be a boolean")),
                };
            }
            let mut raw = false;
            if let Some((_, n)) = fields.get("format") {
                if n.scalar()?.0 != "raw" {
                    return Err(at(n.line, "unsupported explicit env_file format"));
                }
                raw = true;
            }
            (*path, required, raw)
        }
        _ => return Err(at(node.line, "unsupported env_file entry")),
    };
    let path = path_node.string()?;
    if path.is_empty() || path.chars().any(char::is_control) {
        return Err(at(
            path_node.line,
            "expected a nonempty local env_file path",
        ));
    }
    Ok(EnvFile {
        path: path.to_owned(),
        line: path_node.line,
        required,
        raw,
    })
}

/// Extract one service from an explicit Compose file layer. Locations are one-based.
/// A valid layer without this service contributes nothing; malformed or unsupported
/// declarations still return errors. No files, environment or Docker daemon are read.
pub fn parse_service_optional(text: &str, service: &str) -> ResultOf<Option<Service>> {
    if text.len() > 4 * 1024 * 1024 {
        return Err("Compose file exceeds 4 MiB limit".into());
    }
    let mut parser = Parser::new_from_str(text);
    let (start, _) = parser.next_token().map_err(scan_error)?;
    let (document, _) = parser.next_token().map_err(scan_error)?;
    if start == Event::StreamStart && document == Event::StreamEnd {
        return Ok(None); // Empty or comment-only overlay.
    }
    if start != Event::StreamStart || document != Event::DocumentStart {
        return Err("expected one Compose document".into());
    }
    let mut remaining = 100_000;
    let root = read_node(&mut parser, 0, &mut remaining)?;
    if parser.next_token().map_err(scan_error)?.0 != Event::DocumentEnd
        || parser.next_token().map_err(scan_error)?.0 != Event::StreamEnd
    {
        return Err("expected exactly one Compose document".into());
    }
    let top = root.mapping()?;
    if let Some((line, _)) = top.get("include") {
        return Err(at(*line, "Compose include is unsupported"));
    }
    let Some((_, services_node)) = top.get("services") else {
        return Ok(None);
    };
    let services = services_node.mapping()?;
    let Some((_, entry_node)) = services.get(service) else {
        return Ok(None);
    };
    let entry = entry_node.mapping()?;
    for key in ["extends", "models", "provider"] {
        if let Some((line, _)) = entry.get(key) {
            return Err(at(
                *line,
                "service uses an unsupported external source of environment",
            ));
        }
    }
    let environment = match entry.get("environment") {
        Some((_, n)) => bindings(n)?,
        None => Vec::new(),
    };
    let env_files = match entry.get("env_file") {
        None => Vec::new(),
        Some((_, n)) => {
            n.ordinary()?;
            match &n.shape {
                Shape::Seq(items) => items.iter().map(file_ref).collect::<ResultOf<_>>()?,
                Shape::Scalar(_, _) => vec![file_ref(n)?],
                _ => return Err(at(n.line, "env_file must be a string or list")),
            }
        }
    };
    Ok(Some(Service {
        environment,
        env_files,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_service(text: &str, service: &str) -> ResultOf<Service> {
        parse_service_optional(text, service)?.ok_or("selected service not present".into())
    }
    fn fails(input: &str) -> String {
        parse_service(input, "web")
            .err()
            .expect("expected rejection")
    }
    #[test]
    fn unrelated_and_empty_layers_contribute_nothing() {
        for layer in [
            "",
            "# Empty override\n",
            "{}",
            "networks: {default: {}}",
            "services: {}",
            "services: {db: {image: postgres}}",
        ] {
            assert!(
                parse_service_optional(layer, "web").unwrap().is_none(),
                "{layer:?}"
            );
        }
        let service = parse_service_optional("services: {web: {}}", "web")
            .unwrap()
            .expect("an explicit empty service is not a missing service");
        assert!(service.environment.is_empty() && service.env_files.is_empty());
    }

    #[test]
    fn missing_service_cannot_mask_relevant_layer_errors() {
        for layer in [
            "include: [a.yml]",
            "include: !reset []\nservices: {db: {}}",
            "services: !override {db: {}}",
            "services: !reset {}",
            "services: {<<: {db: {}}}",
            "services: {db: {}, db: {}}",
            "services: []",
            "services: {web: !reset {}}",
            "services: {web: {env_file: !override []}}",
            "services: {web: {env_file: [{required: false}]}}",
            "services: {web: {environment: !reset []}}",
            "services: {db: {}}\n---\ninclude: [a.yml]",
        ] {
            assert!(parse_service_optional(layer, "web").is_err(), "{layer:?}");
        }
    }

    #[test]
    fn source_line_and_unset_versus_empty() {
        let service = parse_service(
            "# header\nservices:\n  web:\n    environment:\n      BARE:\n      EMPTY: ''\n      LITERAL: 'null'\n      CLEAR: ~\n      BOOL: TRUE\n      NUMBER: 3030\n",
            "web",
        ).unwrap();
        let values = service
            .environment
            .iter()
            .map(|b| (b.key.as_str(), b.value.as_deref(), b.line))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![
                ("BARE", None, 5),
                ("EMPTY", Some(""), 6),
                ("LITERAL", Some("null"), 7),
                ("CLEAR", None, 8),
                ("BOOL", Some("true"), 9),
                ("NUMBER", Some("3030"), 10),
            ]
        );
    }
    #[test]
    fn list_splits_first_equals_and_keeps_order() {
        let s = parse_service("services:\n  web:\n    environment:\n      - 'URL=a=b'\n      - EMPTY=\n      - BARE\n", "web").unwrap();
        assert_eq!(s.environment[0].value.as_deref(), Some("a=b"));
        assert_eq!(s.environment[0].line, 4);
        assert_eq!(s.environment[1].value.as_deref(), Some(""));
        assert!(s.environment[2].value.is_none());
    }
    #[test]
    fn paths_and_long_form_options_keep_positions() {
        let s = parse_service("services:\n  web:\n    env_file:\n      - .base\n      - required: false\n        path: .optional\n        format: raw\n", "web").unwrap();
        assert_eq!(s.env_files.len(), 2);
        assert_eq!(s.env_files[0].line, 4);
        assert!(s.env_files[0].required);
        assert!(!s.env_files[0].raw);
        assert_eq!(s.env_files[1].line, 6);
        assert_eq!(s.env_files[1].path, ".optional");
        assert!(!s.env_files[1].required);
        assert!(s.env_files[1].raw);
    }
    #[test]
    fn common_unquoted_addresses_and_versions_are_strings() {
        let s = parse_service(
            "services: {web: {environment: {BIND: 127.0.0.1, VER: 1.2.3, LABEL: 123-api}}}",
            "web",
        )
        .unwrap();
        assert_eq!(s.environment[0].value.as_deref(), Some("127.0.0.1"));
        assert_eq!(s.environment[1].value.as_deref(), Some("1.2.3"));
        assert_eq!(s.environment[2].value.as_deref(), Some("123-api"));
    }
    #[test]
    fn simple_env_file() {
        let s = parse_service("services: {web: {env_file: .local}}", "web").unwrap();
        assert_eq!(s.env_files[0].path, ".local");
        assert_eq!(s.env_files[0].line, 1);
    }
    #[test]
    fn skips_aliases_in_unrelated_fields_but_not_traced_fields() {
        let prefix = "x-template: &template {AA: test}\nservices:\n  web:\n";
        assert!(parse_service(&format!("{prefix}    labels: *template\n"), "web").is_ok());
        assert!(fails(&format!("{prefix}    environment: *template\n")).contains("aliases"));
        assert!(fails(&format!("{prefix}    environment: {{<<: *template}}\n")).contains("merge"));
        assert!(fails("services: {web: {environment: !reset {}}}").contains("tags"));
    }
    #[test]
    fn refuses_ambiguous_or_external_inputs() {
        for text in [
            "include: [more.yml]\nservices: {web: {}}",
            "services: {web: {extends: base}}",
            "services: {web: {env_file: [{path: f, custom: true}]}}",
            "services: {web: {env_file: [{path: f, required: 'false'}]}}",
            "services: {web: {environment: [A=a, A=b]}}",
            "services: {web: {environment: {A: a, A: b}}}",
            "services: {web: {environment: {A: 0123}}}",
            "services: {web: {environment: {TRUE: x}}}",
            "services: {web: {environment: [null]}}",
            "services: {web: {env_file: false}}",
            "services: {web: {environment: {A: [foo]}}}",
            "services: {web: {}}\n---\nservices: {web: {}}",
        ] {
            assert!(!fails(text).is_empty());
        }
    }
    #[test]
    fn bad_syntax_or_literal_cannot_appear_in_errors() {
        for text in [
            "services: {web: {environment: {A: [DO_NOT_PRINT_7d33}}}",
            "services: {web: {environment: ['bad.DO_NOT_PRINT_7d33=x']}}",
            "services: {web: {env_file: [{path: f, format: DO_NOT_PRINT_7d33}]}}",
            "services: {web: {environment: {A: *DO_NOT_PRINT_7d33}}}",
        ] {
            assert!(!fails(text).contains("DO_NOT_PRINT_7d33"));
        }
    }
}
