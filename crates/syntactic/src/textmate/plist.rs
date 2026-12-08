//! XML property lists, the format of `.tmLanguage` grammars, read into the
//! same JSON value a `.tmLanguage.json` grammar parses to. Only what
//! grammars use is read: `dict`, `array`, `string`, `integer`, `real`,
//! `true`, `false`, `date`, and `data`.

use serde_json::{Map, Number, Value};

use crate::error::Error;

// ========================================================================
// Data Structures
// ========================================================================

/// A cursor over the text of a property list.
struct Reader<'a> {
    /// The text after the cursor.
    rest: &'a str,
}

/// An element's opening tag.
struct Tag<'a> {
    /// The element's name.
    name: &'a str,
    /// Whether it closes itself (`<true/>`), having no content.
    empty: bool,
}

// ========================================================================
// Reader Implementations
// ========================================================================

impl<'a> Reader<'a> {
    /// Skips whitespace, the XML declaration, the doctype, and comments.
    fn skip_misc(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            let skipped = [("<?", "?>"), ("<!--", "-->"), ("<!DOCTYPE", ">")]
                .iter()
                .find_map(|(open, close)| {
                    let after = self.rest.strip_prefix(open)?;
                    Some(
                        after
                            .find(close)
                            .map_or("", |at| &after[at + close.len()..]),
                    )
                });
            match skipped {
                Some(rest) => self.rest = rest,
                None => return,
            }
        }
    }

    /// The opening tag at the cursor, moving past it.
    fn open(&mut self) -> Result<Tag<'a>, Error> {
        self.skip_misc();
        let body = self
            .rest
            .strip_prefix('<')
            .filter(|body| !body.starts_with('/'))
            .ok_or_else(|| invalid("an element"))?;
        let end = body.find('>').ok_or_else(|| invalid("a closed tag"))?;
        let inside = &body[..end];
        self.rest = &body[end + 1..];
        let empty = inside.ends_with('/');
        let inside = inside.trim_end_matches('/');
        let name = inside.split_whitespace().next().unwrap_or("");
        Ok(Tag { name, empty })
    }

    /// Moves past the closing tag of `name`.
    fn close(&mut self, name: &str) -> Result<(), Error> {
        self.skip_misc();
        let after = self
            .rest
            .strip_prefix("</")
            .and_then(|rest| rest.strip_prefix(name))
            .ok_or_else(|| invalid(name))?;
        let end = after.find('>').ok_or_else(|| invalid(name))?;
        self.rest = &after[end + 1..];
        Ok(())
    }

    /// Whether the cursor is at a closing tag.
    fn at_close(&mut self) -> bool {
        self.skip_misc();
        self.rest.starts_with("</")
    }

    /// The text up to the closing tag of `name`, entities decoded.
    fn text(&mut self, name: &str) -> Result<String, Error> {
        let mut text = String::new();
        loop {
            if let Some(after) = self.rest.strip_prefix("<![CDATA[") {
                let end = after.find("]]>").ok_or_else(|| invalid("CDATA"))?;
                text.push_str(&after[..end]);
                self.rest = &after[end + 3..];
                continue;
            }
            if let Some(after) = self.rest.strip_prefix("<!--") {
                self.rest = after.find("-->").map_or("", |end| &after[end + 3..]);
                continue;
            }
            let end = self.rest.find('<').ok_or_else(|| invalid(name))?;
            decode(&self.rest[..end], &mut text);
            self.rest = &self.rest[end..];
            if self.rest.starts_with("</") {
                self.close(name)?;
                return Ok(text);
            }
            if !self.rest.starts_with("<![CDATA[") && !self.rest.starts_with("<!--") {
                return Err(invalid(name));
            }
        }
    }

    /// The value of the element at the cursor.
    fn value(&mut self) -> Result<Value, Error> {
        let tag = self.open()?;
        match tag.name {
            "dict" => self.dict(tag.empty),
            "array" => {
                let mut items = Vec::new();
                if !tag.empty {
                    while !self.at_close() {
                        items.push(self.value()?);
                    }
                    self.close("array")?;
                }
                Ok(Value::Array(items))
            }
            "true" | "false" => {
                if !tag.empty {
                    self.close(tag.name)?;
                }
                Ok(Value::Bool(tag.name == "true"))
            }
            "integer" | "real" => {
                let text = self.content(&tag)?;
                let number = text
                    .trim()
                    .parse::<i64>()
                    .map(Number::from)
                    .ok()
                    .or_else(|| text.trim().parse::<f64>().ok().and_then(Number::from_f64))
                    .ok_or_else(|| invalid("a number"))?;
                Ok(Value::Number(number))
            }
            "string" | "date" | "data" => Ok(Value::String(self.content(&tag)?)),
            other => Err(invalid(other)),
        }
    }

    /// The text of `tag`'s element: empty for a tag that closes itself.
    fn content(&mut self, tag: &Tag<'_>) -> Result<String, Error> {
        match tag.empty {
            true => Ok(String::new()),
            false => self.text(tag.name),
        }
    }

    /// The pairs of a `dict` whose opening tag was just read.
    fn dict(&mut self, empty: bool) -> Result<Value, Error> {
        let mut map = Map::new();
        if empty {
            return Ok(Value::Object(map));
        }
        while !self.at_close() {
            let key = self.open()?;
            if key.name != "key" {
                return Err(invalid("a key"));
            }
            let key = self.content(&key)?;
            let value = self.value()?;
            map.insert(key, value);
        }
        self.close("dict")?;
        Ok(Value::Object(map))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The value of the property list `text`.
pub(crate) fn parse(text: &str) -> Result<Value, Error> {
    let mut reader = Reader { rest: text };
    let tag = reader.open()?;
    if tag.name != "plist" {
        return reader_value_from(tag, &mut reader);
    }
    let value = reader.value()?;
    reader.close("plist")?;
    Ok(value)
}

/// The value of a document whose root element, `tag`, is not `plist`.
fn reader_value_from(tag: Tag<'_>, reader: &mut Reader<'_>) -> Result<Value, Error> {
    match tag.name {
        "dict" => reader.dict(tag.empty),
        other => Err(invalid(other)),
    }
}

/// Appends `raw` to `out` with its XML entities decoded.
fn decode(raw: &str, out: &mut String) {
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find(';') else {
            out.push_str(&rest[at..]);
            return;
        };
        let entity = &after[..end];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
}

/// The error for a property list missing `what`.
fn invalid(what: &str) -> Error {
    Error::Plist(format!("expected {what}"))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn test_a_grammar_property_list_reads_as_its_json() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<!-- a comment -->
	<key>scopeName</key>
	<string>source.a</string>
	<key>patterns</key>
	<array>
		<dict>
			<key>match</key>
			<string>a&amp;&lt;b&#x41;</string>
			<key>applyEndPatternLast</key>
			<integer>1</integer>
		</dict>
		<dict/>
	</array>
	<key>flag</key>
	<true/>
	<key>empty</key>
	<string/>
</dict>
</plist>"#;
        let value = parse(text).expect("parses");
        assert_eq!(
            value,
            json!({
                "scopeName": "source.a",
                "patterns": [{"match": "a&<bA", "applyEndPatternLast": 1}, {}],
                "flag": true,
                "empty": "",
            })
        );
    }

    #[test]
    fn test_an_unclosed_element_is_an_error() {
        assert!(parse("<plist><dict><key>a</key>").is_err());
    }
}
