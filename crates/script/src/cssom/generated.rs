//! Specified and computed CSS Content values. A specified image keeps
//! relative URLs and units. Computed values use the resolved style.
use super::{css_string, effects, images, tokens_to_css, with_doc, ComputedStyle, NodeRef, Token};
use rabbithole_css::media::escape_ident;
use rabbithole_style::{props::content, Content, ContentItem, CounterStyleRef, ListStyleType};

fn counter(name: &str, sep: Option<&str>, style: &CounterStyleRef) -> String {
    let mut css = match sep {
        Some(sep) => format!("counters({}, {}", escape_ident(name), css_string(sep)),
        None => format!("counter({}", escape_ident(name)),
    };
    match style {
        CounterStyleRef::Type(ListStyleType::Decimal) => {}
        CounterStyleRef::Type(t) => css.push_str(&format!(", {}", t.css_name())),
        CounterStyleRef::Named(n) => css.push_str(&format!(", {}", escape_ident(n))),
        CounterStyleRef::Symbols(system, symbols) => {
            css.push_str(", symbols(");
            if system != "symbolic" {
                css.push_str(system);
                css.push(' ');
            }
            css.push_str(&symbols.iter().map(|s| css_string(s)).collect::<Vec<_>>().join(" "));
            css.push(')');
        }
    }
    css.push(')');
    css
}

fn item(value: &ContentItem, node: Option<NodeRef>) -> String {
    match value {
        ContentItem::String(s) => css_string(s),
        ContentItem::Attr(n) => match node {
            Some(el) => with_doc(el.doc, |d| css_string(d.attr(el.node, n).unwrap_or(""))),
            None => format!("attr({})", escape_ident(n)),
        },
        ContentItem::Counter(name, style) => counter(name, None, style),
        ContentItem::Counters(name, sep, style) => counter(name, Some(sep), style),
        ContentItem::OpenQuote => "open-quote".into(),
        ContentItem::CloseQuote => "close-quote".into(),
        ContentItem::NoOpenQuote => "no-open-quote".into(),
        ContentItem::NoCloseQuote => "no-close-quote".into(),
        ContentItem::Url(u) => format!("url({})", css_string(u)),
        ContentItem::ScaledUrl(u, r) => format!("image-set(url({}) {}dppx)", css_string(u), effects::num(*r)),
        ContentItem::Image(image) => images::image(image),
    }
}

fn serialize(main: &Content, alt: &[ContentItem], specified: Option<&[&[Token]]>, node: Option<NodeRef>) -> Option<String> {
    let items = match main {
        Content::Normal => return Some("normal".into()),
        Content::None => return Some("none".into()),
        Content::Items(items) => items,
    };
    let mut out = Vec::with_capacity(items.len() + alt.len());
    for (i, v) in items.iter().enumerate() {
        if let Some(parts) = specified {
            let c = *parts.get(i)?;
            if matches!(v, ContentItem::Image(_) | ContentItem::ScaledUrl(..))
                || matches!(v, ContentItem::Url(_)) && matches!(c.first(), Some(Token::Function(f)) if !f.eq_ignore_ascii_case("url")) {
                out.push(images::specified_value("content", c)?);
                continue;
            }
        }
        out.push(item(v, node));
    }
    if !alt.is_empty() {
        out.push("/".into());
        out.extend(alt.iter().map(|v| item(v, node)));
    }
    Some(out.join(" "))
}

pub(super) fn specified(tokens: &[Token], parts: &[&[Token]]) -> Option<String> {
    if let Some(valid) = content::pending(tokens) {
        return valid.then(|| tokens_to_css(tokens));
    }
    let value = content::specified(parts)?;
    serialize(&value.main, &value.alternative, Some(parts), None)
}

pub(super) fn computed(style: &ComputedStyle, node: Option<NodeRef>) -> String {
    let (main, alt) = style.generated_content();
    serialize(main, alt, None, node).unwrap_or_default()
}
