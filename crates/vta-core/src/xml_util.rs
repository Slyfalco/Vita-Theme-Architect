//! Small helpers for the kept theme.xml elements (`XmlNode`), shared by the plugin modules.

use crate::theme::XmlNode;

/// A new element with no children.
pub(crate) fn element(name: &str, attrs: Vec<(String, String)>, text: &str) -> XmlNode {
    XmlNode::Element { name: name.into(), attrs, text: text.into(), children: Vec::new() }
}

/// Whether `n` is an element called `want`.
pub(crate) fn is(n: &XmlNode, want: &str) -> bool {
    matches!(n, XmlNode::Element { name, .. } if name == want)
}

/// An element's children (none for a comment).
pub(crate) fn kids(n: &XmlNode) -> &[XmlNode] {
    match n {
        XmlNode::Element { children, .. } => children,
        XmlNode::Comment(_) => &[],
    }
}

/// An element's children, to change (`None` for a comment).
pub(crate) fn kids_mut(n: &mut XmlNode) -> Option<&mut Vec<XmlNode>> {
    match n {
        XmlNode::Element { children, .. } => Some(children),
        XmlNode::Comment(_) => None,
    }
}

/// The first element called `name` in a list.
pub(crate) fn child<'a>(list: &'a [XmlNode], name: &str) -> Option<&'a XmlNode> {
    list.iter().find(|c| is(c, name))
}

/// An attribute's value in an attribute list.
pub(crate) fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// An element's attribute (`None` for a comment).
pub(crate) fn node_attr<'a>(n: &'a XmlNode, name: &str) -> Option<&'a str> {
    match n {
        XmlNode::Element { attrs, .. } => attr(attrs, name),
        XmlNode::Comment(_) => None,
    }
}

/// Sets (or with `None` removes) an attribute, keeping the others' order.
pub(crate) fn set(attrs: &mut Vec<(String, String)>, name: &str, value: Option<String>) {
    let at = attrs.iter().position(|(k, _)| k == name);
    match (at, value) {
        (Some(i), Some(v)) => attrs[i].1 = v,
        (None, Some(v)) => attrs.push((name.to_string(), v)),
        (Some(i), None) => {
            attrs.remove(i);
        }
        (None, None) => {}
    }
}
