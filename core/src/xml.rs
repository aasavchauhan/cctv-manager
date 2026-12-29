//! A small XML tree that can be read from a camera, changed, and sent back.

pub const S: &str = "http://www.w3.org/2003/05/soap-envelope";
pub const TT: &str = "http://www.onvif.org/ver10/schema";
pub const TDS: &str = "http://www.onvif.org/ver10/device/wsdl";
pub const TRT: &str = "http://www.onvif.org/ver10/media/wsdl";
pub const TR2: &str = "http://www.onvif.org/ver20/media/wsdl";
pub const TIMG: &str = "http://www.onvif.org/ver20/imaging/wsdl";

const PREFIXES: [(&str, &str); 6] =
    [("s", S), ("tt", TT), ("tds", TDS), ("trt", TRT), ("tr2", TR2), ("timg", TIMG)];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct El {
    pub ns: String,
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<El>,
    pub text: String,
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The namespace declarations every request carries.
pub fn declarations() -> String {
    PREFIXES.iter().map(|(p, u)| format!(" xmlns:{p}=\"{u}\"")).collect()
}

/// Real answers are about 10 levels deep and have some thousand parts. Anything far beyond that is an attack on the memory.
const DEEPEST: u32 = 64;
const MOST: u32 = 200_000;

impl El {
    pub fn new(ns: &str, name: &str) -> El {
        El { ns: ns.into(), name: name.into(), ..Default::default() }
    }

    pub fn leaf(ns: &str, name: &str, text: impl ToString) -> El {
        El { text: text.to_string(), ..El::new(ns, name) }
    }

    /// Parse a document. Document type declarations are refused by the parser's defaults.
    pub fn parse(s: &str) -> Option<El> {
        let limits = roxmltree::ParsingOptions { nodes_limit: MOST, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(s, limits).ok()?;
        Self::from_node(doc.root_element(), 1)
    }

    /// None when it is nested too deeply. Counting here, on the finished tree, leaves nothing to trick.
    fn from_node(n: roxmltree::Node, level: u32) -> Option<El> {
        if level > DEEPEST {
            return None;
        }
        Some(El {
            ns: n.tag_name().namespace().unwrap_or("").into(),
            name: n.tag_name().name().into(),
            attrs: n.attributes().filter(|a| a.namespace().is_none()).map(|a| (a.name().into(), a.value().into())).collect(),
            kids: n.children().filter(|c| c.is_element()).map(|c| Self::from_node(c, level + 1)).collect::<Option<_>>()?,
            text: n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>().trim().into(),
        })
    }

    /// Follow a path of element names, e.g. "Resolution/Width".
    pub fn at(&self, path: &str) -> Option<&El> {
        path.split('/').try_fold(self, |e, n| e.kids.iter().find(|k| k.name == n))
    }

    pub fn at_mut(&mut self, path: &str) -> Option<&mut El> {
        let mut e = self;
        for n in path.split('/') {
            e = e.kids.iter_mut().find(|k| k.name == n)?;
        }
        Some(e)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.kids.iter().filter(move |k| k.name == name)
    }

    pub fn deep(&self, name: &str) -> Vec<&El> {
        let mut out = vec![];
        for k in &self.kids {
            if k.name == name {
                out.push(k);
            }
            out.extend(k.deep(name));
        }
        out
    }

    pub fn str(&self, path: &str) -> &str {
        self.at(path).map(|e| e.text.as_str()).unwrap_or("")
    }

    pub fn num(&self, path: &str) -> f32 {
        self.str(path).parse().unwrap_or(0.0)
    }

    pub fn attr(&self, name: &str) -> &str {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    pub fn set_attr(&mut self, name: &str, value: &str) {
        if let Some(a) = self.attrs.iter_mut().find(|(k, _)| k == name) {
            a.1 = value.into();
        }
    }

    /// Change the text of an element the camera reported. False when it is not there.
    pub fn set(&mut self, path: &str, value: impl ToString) -> bool {
        self.at_mut(path).map(|e| e.text = value.to_string()).is_some()
    }

    pub fn write(&self) -> String {
        let (tag, decl) = match PREFIXES.iter().find(|(_, u)| *u == self.ns) {
            Some((p, _)) => (format!("{p}:{}", self.name), String::new()),
            None => (self.name.clone(), format!(" xmlns=\"{}\"", escape(&self.ns))),
        };
        let attrs: String = self.attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", escape(v))).collect();
        let kids: String = self.kids.iter().map(El::write).collect();
        format!("<{tag}{decl}{attrs}>{}{kids}</{tag}>", escape(&self.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_endless_nesting() {
        let n = 20_000;
        assert!(El::parse(&format!("{}{}", "<a>".repeat(n), "</a>".repeat(n))).is_none());
        assert!(El::parse(&"<a>".repeat(n)).is_none());
        let wide = format!("<a>{}</a>", "<b/><c x='1'>t</c>".repeat(500));
        assert_eq!(El::parse(&wide).unwrap().kids.len(), 1000);
    }

    /// One answer like these, from anybody on the Wi-Fi, used to close the app.
    #[test]
    fn tricks_that_hide_nesting_are_refused() {
        let n = 20_000;
        // A small stack, so that reading level by level shows up here and not on a phone.
        let small = std::thread::Builder::new().stack_size(256 * 1024);
        small.spawn(move || {
            assert!(El::parse(&format!("{}{}", "<a>/>".repeat(n), "</a>".repeat(n))).is_none());
            assert!(El::parse(&format!("{}{}", "<a><!--/>-->".repeat(n), "</a>".repeat(n))).is_none());
            assert!(El::parse(&format!("{}{}", "<a b='/>'>".repeat(n), "</a>".repeat(n))).is_none());
            assert!(El::parse(&"<a>/>".repeat(n)).is_none());
        }).unwrap().join().unwrap();
    }
}
