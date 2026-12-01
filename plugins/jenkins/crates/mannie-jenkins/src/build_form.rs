//! Pure-Rust parser for Jenkins's read-only "Build with Parameters" HTML form
//! (`GET <job_url>/build?delay=0sec`) and same-origin `fillValueItems`
//! (`ListBoxModel`) JSON endpoints.
//!
//! Many production Jenkins parameter plugins (Active Choices, Extended Choice
//! with Groovy or property files, Extensible Choice with dynamic providers, Git
//! Parameter, List Git Branches, Dynamic Choice, etc.) omit their option lists
//! from `/api/json` while still rendering them on the job's read-only build
//! form. This module extracts those options without adding third-party HTML
//! crates and without ever exposing password parameter values.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

/// Options extracted for one parameter from Jenkins's build form HTML.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct HtmlParamOptions {
    pub(crate) choices: Vec<String>,
    pub(crate) selected_default: Option<String>,
    pub(crate) fill_url: Option<String>,
    pub(crate) fill_depends_on: Option<String>,
}

/// Returns true when `raw_type` is Jenkins core's static `ChoiceParameterDefinition`,
/// whose `/api/json` `choices` array is authoritative when non-empty.
pub(crate) fn is_core_static_choice(raw_type: &str) -> bool {
    raw_type == "hudson.model.ChoiceParameterDefinition" || raw_type == "ChoiceParameterDefinition"
}

/// Returns true when an `Other` parameter type is a file upload parameter
/// (never a dropdown, so it should not trigger a build-form HTML fetch).
pub(crate) fn is_file_parameter_type(raw_type: &str) -> bool {
    raw_type.contains("FileParameter")
}

/// Deduplicates `items` while preserving the order of first occurrence.
pub(crate) fn dedup_preserving_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());

    for item in items {
        if seen.insert(item.clone()) {
            out.push(item);
        }
    }

    out
}

/// Resolves a `<select fillurl="...">` attribute against the job's build form
/// URL and validates that it stays on the exact same scheme, host, port and
/// reverse-proxy base path as `base_url` and targets a Jenkins
/// `descriptorByName/.../fill*Items` form-fill endpoint.
pub(crate) fn resolve_same_origin_fill_url(
    base_url: &str,
    job_url: &str,
    raw_fill_url: &str,
    fill_depends_on: Option<&str>,
    param_name: &str,
) -> Option<String> {
    let trimmed = raw_fill_url.trim();

    if trimmed.is_empty() {
        return None;
    }

    let base = url::Url::parse(base_url).ok()?;
    let page_url = url::Url::parse(&format!("{job_url}/build")).ok()?;
    let mut resolved = page_url.join(trimmed).ok()?;

    if resolved.scheme() != base.scheme()
        || resolved.host_str() != base.host_str()
        || resolved.port_or_known_default() != base.port_or_known_default()
        || !resolved.username().is_empty()
        || resolved.password().is_some()
    {
        return None;
    }

    let base_path = base.path().trim_end_matches('/');

    if !base_path.is_empty() {
        let rest = resolved.path().strip_prefix(base_path)?;

        if !rest.is_empty() && !rest.starts_with('/') {
            return None;
        }
    }

    let path_trimmed = resolved.path().trim_end_matches('/');

    if !path_trimmed.contains("/descriptorByName/") || !path_trimmed.ends_with("Items") {
        return None;
    }

    if let Some(depends) = fill_depends_on {
        let existing_keys: HashSet<String> = resolved
            .query_pairs()
            .map(|(k, _)| k.into_owned())
            .collect();

        for dep in depends.split_whitespace() {
            if matches!(dep, "param" | "name") && !existing_keys.contains(dep) {
                resolved.query_pairs_mut().append_pair(dep, param_name);
            }
        }
    }

    Some(resolved.into())
}

/// Parses Jenkins's `ListBoxModel` JSON (`{"values": [{"value": ..., "name": ..., "selected": ...}]}`)
/// or a plain JSON string array returned by a `fill*Items` endpoint.
pub(crate) fn parse_fill_items_json(body: &Value) -> (Vec<String>, Option<String>) {
    let entries = if let Some(arr) = body.get("values").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = body.as_array() {
        arr.as_slice()
    } else {
        return (Vec::new(), None);
    };

    let mut choices = Vec::with_capacity(entries.len());
    let mut selected = None;

    for entry in entries {
        if let Some(obj) = entry.as_object() {
            let value = obj
                .get("value")
                .or_else(|| obj.get("name"))
                .and_then(scalar_to_string);

            if let Some(val) = value {
                let is_selected = obj
                    .get("selected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);

                if is_selected && selected.is_none() {
                    selected = Some(val.clone());
                }

                choices.push(val);
            }
        } else if let Some(val) = scalar_to_string(entry) {
            choices.push(val);
        }
    }

    (dedup_preserving_order(choices), selected)
}

/// Extracts per-parameter dropdown choices, selected defaults and `fillurl`
/// endpoints from Jenkins's "Build with Parameters" HTML form.
///
/// Each parameter block is anchored on Jenkins's standard hidden name field
/// `<input name="name" type="hidden" value="PARAM_NAME">` and ends at the next
/// parameter anchor or `</form>`. Blocks containing `<input type="password">`
/// are discarded so password values are never captured.
pub(crate) fn parse_build_form_html(html: &str) -> HashMap<String, HtmlParamOptions> {
    let mut results: HashMap<String, HtmlParamOptions> = HashMap::new();
    let mut state = ParserState::default();
    let bytes = html.as_bytes();
    let mut pos = 0;

    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            let next_lt = find_byte(bytes, b'<', pos).unwrap_or(bytes.len());

            if let Some(option) = state.active_option.as_mut() {
                option.text.push_str(&html[pos..next_lt]);
            }

            pos = next_lt;
            continue;
        }

        if html[pos..].starts_with("<!--") {
            pos = find_subslice(bytes, b"-->", pos + 4).map_or(bytes.len(), |end| end + 3);
            continue;
        }

        let Some(tag_end) = find_tag_end(bytes, pos + 1) else {
            break;
        };
        let raw_tag = &html[pos + 1..tag_end];
        pos = tag_end + 1;

        let Some(tag) = parse_tag(raw_tag) else {
            continue;
        };

        if !tag.is_closing
            && !tag.is_self_closing
            && matches!(tag.name.as_str(), "script" | "style")
        {
            pos = skip_raw_text_element(html, pos, &tag.name);
            continue;
        }

        state.handle_tag(&tag, &mut results);
    }

    state.finish_block(&mut results);
    results
}

#[derive(Debug, Default)]
struct SelectCapture {
    choices: Vec<String>,
    selected_default: Option<String>,
    fill_url: Option<String>,
    fill_depends_on: Option<String>,
}

impl SelectCapture {
    fn has_data(&self) -> bool {
        !self.choices.is_empty() || self.fill_url.is_some()
    }
}

#[derive(Debug)]
struct ActiveBlock {
    name: String,
    has_password: bool,
    preferred_select: SelectCapture,
    fallback_select: SelectCapture,
    input_choices: Vec<String>,
    input_selected: Option<String>,
}

impl ActiveBlock {
    fn new(name: String) -> Self {
        Self {
            name,
            has_password: false,
            preferred_select: SelectCapture::default(),
            fallback_select: SelectCapture::default(),
            input_choices: Vec::new(),
            input_selected: None,
        }
    }

    fn has_any_data(&self) -> bool {
        self.preferred_select.has_data()
            || self.fallback_select.has_data()
            || !self.input_choices.is_empty()
    }

    fn into_options(self) -> Option<(String, HtmlParamOptions)> {
        if self.has_password {
            return None;
        }

        let options = if self.preferred_select.has_data() {
            HtmlParamOptions {
                choices: dedup_preserving_order(self.preferred_select.choices),
                selected_default: self.preferred_select.selected_default,
                fill_url: self.preferred_select.fill_url,
                fill_depends_on: self.preferred_select.fill_depends_on,
            }
        } else if self.fallback_select.has_data() {
            HtmlParamOptions {
                choices: dedup_preserving_order(self.fallback_select.choices),
                selected_default: self.fallback_select.selected_default,
                fill_url: self.fallback_select.fill_url,
                fill_depends_on: self.fallback_select.fill_depends_on,
            }
        } else if !self.input_choices.is_empty() {
            HtmlParamOptions {
                choices: dedup_preserving_order(self.input_choices),
                selected_default: self.input_selected,
                fill_url: None,
                fill_depends_on: None,
            }
        } else {
            return None;
        };

        Some((self.name, options))
    }
}

#[derive(Debug)]
struct ActiveSelect {
    is_preferred: bool,
    capture: SelectCapture,
}

#[derive(Debug)]
struct ActiveOption {
    value_attr: Option<String>,
    selected: bool,
    disabled: bool,
    text: String,
}

#[derive(Debug, Default)]
struct ParserState {
    block: Option<ActiveBlock>,
    active_select: Option<ActiveSelect>,
    active_option: Option<ActiveOption>,
}

impl ParserState {
    fn handle_tag(&mut self, tag: &HtmlTag, results: &mut HashMap<String, HtmlParamOptions>) {
        if tag.is_closing {
            match tag.name.as_str() {
                "option" => self.finish_option(),
                "select" => self.finish_select(),
                "form" => self.finish_block(results),
                _ => {}
            }
            return;
        }

        match tag.name.as_str() {
            "input" => self.handle_input(tag, results),
            "select" => self.handle_select_open(tag),
            "option" => self.handle_option_open(tag),
            _ => {}
        }
    }

    fn handle_input(&mut self, tag: &HtmlTag, results: &mut HashMap<String, HtmlParamOptions>) {
        let input_type = tag
            .attr("type")
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let input_name = tag.attr("name").unwrap_or("");

        if input_type == "hidden"
            && input_name.eq_ignore_ascii_case("name")
            && let Some(param_name) = tag.attr("value").map(str::trim).filter(|s| !s.is_empty())
        {
            let same_empty_block = self
                .block
                .as_ref()
                .is_some_and(|b| b.name == param_name && !b.has_any_data());

            if !same_empty_block {
                self.finish_block(results);
                self.block = Some(ActiveBlock::new(param_name.to_owned()));
            }
            return;
        }

        let Some(block) = self.block.as_mut() else {
            return;
        };

        if input_type == "password" {
            block.has_password = true;
            return;
        }

        if matches!(input_type.as_str(), "radio" | "checkbox")
            && !tag.has_attr("disabled")
            && (input_name.eq_ignore_ascii_case("value") || input_name == block.name)
            && let Some(val) = tag.attr("value")
        {
            if tag.has_attr("checked") && block.input_selected.is_none() {
                block.input_selected = Some(val.to_owned());
            }

            block.input_choices.push(val.to_owned());
        }
    }

    fn handle_select_open(&mut self, tag: &HtmlTag) {
        if self.block.is_none() {
            return;
        }

        self.finish_select();

        let Some(block) = self.block.as_ref() else {
            return;
        };
        let select_name = tag.attr("name").unwrap_or("");
        let is_preferred = select_name.eq_ignore_ascii_case("value") || select_name == block.name;
        let fill_url = tag
            .attr("fillurl")
            .or_else(|| tag.attr("data-fillurl"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let fill_depends_on = tag
            .attr("filldependson")
            .or_else(|| tag.attr("data-filldependson"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        self.active_select = Some(ActiveSelect {
            is_preferred,
            capture: SelectCapture {
                choices: Vec::new(),
                selected_default: None,
                fill_url,
                fill_depends_on,
            },
        });

        if tag.is_self_closing {
            self.finish_select();
        }
    }

    fn handle_option_open(&mut self, tag: &HtmlTag) {
        if self.active_select.is_none() {
            return;
        }

        self.finish_option();
        self.active_option = Some(ActiveOption {
            value_attr: tag.attr("value").map(str::to_owned),
            selected: tag.has_attr("selected"),
            disabled: tag.has_attr("disabled"),
            text: String::new(),
        });

        if tag.is_self_closing {
            self.finish_option();
        }
    }

    fn finish_option(&mut self) {
        let Some(option) = self.active_option.take() else {
            return;
        };

        if option.disabled {
            return;
        }

        let Some(select) = self.active_select.as_mut() else {
            return;
        };
        let value = match option.value_attr {
            Some(attr_val) => attr_val,
            None => unescape_html_entities(option.text.trim()),
        };

        if option.selected && select.capture.selected_default.is_none() {
            select.capture.selected_default = Some(value.clone());
        }

        select.capture.choices.push(value);
    }

    fn finish_select(&mut self) {
        self.finish_option();

        let Some(ActiveSelect {
            is_preferred,
            capture,
        }) = self.active_select.take()
        else {
            return;
        };

        let Some(block) = self.block.as_mut() else {
            return;
        };

        if is_preferred {
            if !block.preferred_select.has_data()
                || capture.choices.len() > block.preferred_select.choices.len()
            {
                block.preferred_select = capture;
            }
        } else if !block.fallback_select.has_data() {
            block.fallback_select = capture;
        }
    }

    fn finish_block(&mut self, results: &mut HashMap<String, HtmlParamOptions>) {
        self.finish_select();

        let Some(block) = self.block.take() else {
            return;
        };

        if let Some((name, options)) = block.into_options() {
            match results.get_mut(&name) {
                Some(existing) => {
                    if existing.choices.is_empty() && !options.choices.is_empty() {
                        existing.choices = options.choices;
                    }
                    if existing.selected_default.is_none() && options.selected_default.is_some() {
                        existing.selected_default = options.selected_default;
                    }
                    if existing.fill_url.is_none() && options.fill_url.is_some() {
                        existing.fill_url = options.fill_url;
                        existing.fill_depends_on = options.fill_depends_on;
                    }
                }
                None => {
                    results.insert(name, options);
                }
            }
        }
    }
}

#[derive(Debug)]
struct HtmlTag {
    name: String,
    is_closing: bool,
    is_self_closing: bool,
    attrs: Vec<(String, Option<String>)>,
}

impl HtmlTag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.as_deref())
    }

    fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    }
}

fn parse_tag(raw: &str) -> Option<HtmlTag> {
    let trimmed = raw.trim();

    if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
        return None;
    }

    let (is_closing, after_slash) = match trimmed.strip_prefix('/') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, trimmed),
    };
    let (is_self_closing, content) = if is_closing {
        (false, after_slash)
    } else {
        match after_slash.strip_suffix('/') {
            Some(rest) => (true, rest.trim_end()),
            None => (false, after_slash),
        }
    };

    let bytes = content.as_bytes();
    let mut i = 0;

    while i < bytes.len() && is_tag_name_byte(bytes[i]) {
        i += 1;
    }

    if i == 0 {
        return None;
    }

    let name = content[..i].to_ascii_lowercase();
    let mut attrs = Vec::new();

    if !is_closing {
        parse_attributes(&content[i..], &mut attrs);
    }

    Some(HtmlTag {
        name,
        is_closing,
        is_self_closing,
        attrs,
    })
}

fn parse_attributes(input: &str, out: &mut Vec<(String, Option<String>)>) {
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }

        if i >= bytes.len() {
            break;
        }

        let name_start = i;

        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }

        if i == name_start {
            i += 1;
            continue;
        }

        let attr_name = input[name_start..i].to_ascii_lowercase();

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;

            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }

            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                let val_start = i + 1;
                i = val_start;

                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }

                let raw_val = &input[val_start..i];
                out.push((attr_name, Some(unescape_html_entities(raw_val))));

                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let val_start = i;

                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }

                let raw_val = &input[val_start..i];
                out.push((attr_name, Some(unescape_html_entities(raw_val))));
            }
        } else {
            out.push((attr_name, None));
        }
    }
}

fn is_tag_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')
}

fn find_byte(haystack: &[u8], needle: u8, start: usize) -> Option<usize> {
    haystack[start..]
        .iter()
        .position(|&b| b == needle)
        .map(|offset| start + offset)
}

fn find_subslice(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start + needle.len() > haystack.len() {
        return None;
    }

    haystack[start..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| start + offset)
}

fn find_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];

        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }

        i += 1;
    }

    None
}

fn skip_raw_text_element(html: &str, start: usize, tag_name: &str) -> usize {
    let bytes = html.as_bytes();
    let needle = format!("</{tag_name}");
    let needle_bytes = needle.as_bytes();
    let mut i = start;

    while i + needle_bytes.len() <= bytes.len() {
        if bytes[i..i + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes) {
            let after = i + needle_bytes.len();

            if after >= bytes.len() || bytes[after].is_ascii_whitespace() || bytes[after] == b'>' {
                return find_byte(bytes, b'>', after).map_or(bytes.len(), |gt| gt + 1);
            }
        }

        i += 1;
    }

    bytes.len()
}

/// Decodes standard HTML named and numeric character references.
pub(crate) fn unescape_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(semi) = find_byte(bytes, b';', i + 1)
            && semi - i <= 12
        {
            let entity = &input[i + 1..semi];

            if let Some(decoded) = decode_html_entity(entity) {
                out.push(decoded);
                i = semi + 1;
                continue;
            }
        }

        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let numeric = entity.strip_prefix('#')?;
            let code = if let Some(hex) = numeric
                .strip_prefix('x')
                .or_else(|| numeric.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                numeric.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn scalar_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(num) => Some(num.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        parse_build_form_html, parse_fill_items_json, resolve_same_origin_fill_url,
        unescape_html_entities,
    };

    #[test]
    fn parses_active_choices_select_html_and_ignores_decoy_scripts_and_passwords() {
        let html = r#"
            <header>
              <select name="theme"><option value="dark">dark</option></select>
            </header>
            <form method="post" action="build?delay=0sec">
              <div class="jenkins-form-item">
                <div name="parameter">
                  <input name="name" type="hidden" value="REGION">
                  <div class="active-choice">
                    <input type="text" class="uno_choice_filter" placeholder="Filter">
                    <select name="value">
                      <option value="">-- none --</option>
                      <option value="us-east-1" selected="selected">US East</option>
                      <option value="eu-west-1">EU West &amp; UK</option>
                      <option disabled value="deprecated">Deprecated</option>
                      <option>ap-south-1</option>
                    </select>
                    <script>var decoy = '<option value="evil">evil</option>';</script>
                  </div>
                </div>
              </div>
              <div name="parameter">
                <input name="name" type="hidden" value="TIER">
                <input type="radio" name="value" value="gold">
                <input type="radio" name="value" value="silver" checked="checked">
              </div>
              <div name="parameter">
                <input name="name" type="hidden" value="SECRET_TOKEN">
                <input type="password" name="value" value="super-secret">
                <select name="value"><option value="leaked">leaked</option></select>
              </div>
              <div name="parameter">
                <input name="name" type="hidden" value="BRANCH">
                <select name="value" fillurl="/jenkins/job/deploy/descriptorByName/net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition/fillValueItems?param=BRANCH"></select>
              </div>
            </form>
            <footer>
              <select name="value"><option value="footer-opt">footer-opt</option></select>
            </footer>
        "#;

        let parsed = parse_build_form_html(html);

        let region = parsed.get("REGION").expect("REGION options");
        assert_eq!(
            region.choices,
            vec!["", "us-east-1", "eu-west-1", "ap-south-1"]
        );
        assert_eq!(region.selected_default.as_deref(), Some("us-east-1"));

        let tier = parsed.get("TIER").expect("TIER radio options");
        assert_eq!(tier.choices, vec!["gold", "silver"]);
        assert_eq!(tier.selected_default.as_deref(), Some("silver"));

        assert!(!parsed.contains_key("SECRET_TOKEN"));

        let branch = parsed.get("BRANCH").expect("BRANCH fillurl");
        assert_eq!(branch.choices, Vec::<String>::new());
        assert_eq!(
            branch.fill_url.as_deref(),
            Some(
                "/jenkins/job/deploy/descriptorByName/net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition/fillValueItems?param=BRANCH"
            )
        );
    }

    #[test]
    fn validates_same_origin_and_descriptor_fill_urls() {
        let base = "https://ci.example.com/jenkins";
        let job = "https://ci.example.com/jenkins/job/team-a/job/deploy";

        let valid_rel = resolve_same_origin_fill_url(
            base,
            job,
            "/jenkins/job/team-a/job/deploy/descriptorByName/GitParameterDefinition/fillValueItems?param=BRANCH",
            None,
            "BRANCH",
        );
        assert_eq!(
            valid_rel.as_deref(),
            Some(
                "https://ci.example.com/jenkins/job/team-a/job/deploy/descriptorByName/GitParameterDefinition/fillValueItems?param=BRANCH"
            )
        );

        let with_depends = resolve_same_origin_fill_url(
            base,
            job,
            "/jenkins/job/team-a/job/deploy/descriptorByName/GitParameterDefinition/fillValueItems",
            Some("param"),
            "BRANCH",
        );
        assert_eq!(
            with_depends.as_deref(),
            Some(
                "https://ci.example.com/jenkins/job/team-a/job/deploy/descriptorByName/GitParameterDefinition/fillValueItems?param=BRANCH"
            )
        );

        assert!(
            resolve_same_origin_fill_url(
                base,
                job,
                "https://evil.example.com/jenkins/descriptorByName/X/fillValueItems",
                None,
                "X"
            )
            .is_none()
        );
        assert!(
            resolve_same_origin_fill_url(
                base,
                job,
                "//evil.example.com/jenkins/descriptorByName/X/fillValueItems",
                None,
                "X"
            )
            .is_none()
        );
        assert!(
            resolve_same_origin_fill_url(
                base,
                job,
                "http://ci.example.com/jenkins/descriptorByName/X/fillValueItems",
                None,
                "X"
            )
            .is_none()
        );
        assert!(
            resolve_same_origin_fill_url(
                base,
                job,
                "/jenkins2/descriptorByName/X/fillValueItems",
                None,
                "X"
            )
            .is_none()
        );
        assert!(
            resolve_same_origin_fill_url(
                base,
                job,
                "/jenkins/job/team-a/job/deploy/build",
                None,
                "X"
            )
            .is_none()
        );
        assert!(resolve_same_origin_fill_url(base, job, "/jenkins/script", None, "X").is_none());
    }

    #[test]
    fn parses_listbox_model_and_unescapes_html_entities() {
        let body = json!({
            "values": [
                { "name": "origin/main", "value": "origin/main", "selected": true },
                { "name": "origin/release-2", "value": "origin/release-2", "selected": false },
                { "name": "origin/main", "value": "origin/main", "selected": false }
            ]
        });
        let (choices, selected) = parse_fill_items_json(&body);
        assert_eq!(choices, vec!["origin/main", "origin/release-2"]);
        assert_eq!(selected.as_deref(), Some("origin/main"));

        assert_eq!(
            unescape_html_entities("a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#x2F;f&#x27;"),
            "a & b <c> \"d\" 'e/f'"
        );
    }
}
