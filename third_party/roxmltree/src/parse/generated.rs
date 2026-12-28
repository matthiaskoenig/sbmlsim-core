//! Writer-side offsets for generated, unprefixed XML. The source buffer can move
//! while it grows. Bind slices only after the serializer has frozen the bytes.
use super::{build, tokenizer, Context, Document, Error, ParsingOptions, Result, StrSpan, Stream};
use alloc::vec::Vec;
use memchr::memchr_iter;
use tokenizer::{ElementEnd, Token, XmlEvents};

#[derive(Debug)]
enum Kind {
    Start,
    Attribute(u16),
    Open,
    Empty,
    Close,
    Content,
    Newline,
}

#[derive(Debug)]
struct Mark {
    kind: Kind,
    end: u32,
}

/// Structural index recorded by a trusted serializer. The caller supplies
/// well-formed markup with fixed, unprefixed names and escaped attributes.
/// Content from external sources must always use [Generated::content].
/// Never use this API to accept or validate arbitrary XML documents.
#[derive(Debug, Default)]
pub struct Generated {
    marks: Vec<Mark>,
    nodes: usize,
    attributes: usize,
}

impl Generated {
    fn mark(&mut self, kind: Kind, end: usize) {
        self.marks.push(Mark {
            kind,
            end: end as u32,
        });
    }

    /// End of a generated `<name`.
    pub fn start(&mut self, end: usize) {
        self.nodes += 1;
        self.mark(Kind::Start, end);
    }

    /// End of a generated ` name="value"`, with the byte length of its name.
    pub fn attribute(&mut self, end: usize, name_len: usize) {
        self.attributes += 1;
        self.mark(Kind::Attribute(name_len as u16), end);
    }

    /// End of a generated `>`.
    pub fn open(&mut self, end: usize) {
        self.mark(Kind::Open, end);
    }

    /// End of a generated `/>`.
    pub fn empty(&mut self, end: usize) {
        self.mark(Kind::Empty, end);
    }

    /// End of a generated `</name>`.
    pub fn close(&mut self, end: usize) {
        self.mark(Kind::Close, end);
    }

    /// End of a raw fragment. Parse this range with the normal tokenizer.
    pub fn content(&mut self, text: &str) {
        // Apply the parser's capacity estimates only to opaque fragments.
        // Counting as the writer appends keeps these bytes hot and avoids
        // repeated growth of the node arena on MathML-heavy documents.
        let start = self.marks.last().map_or(0, |mark| mark.end as usize);
        let fragment = &text.as_bytes()[start..];
        self.nodes += memchr_iter(b'<', fragment).count().min(fragment.len() / 4);
        self.attributes += memchr_iter(b'=', fragment).count().min(fragment.len() / 5);
        self.mark(Kind::Content, text.len());
    }

    /// End of one generated line feed.
    pub fn newline(&mut self, end: usize) {
        self.nodes += 1;
        self.mark(Kind::Newline, end);
    }

    /// Bind the index to the exact UTF-8 bytes used to record it, starting
    /// after the declaration. All positions are absolute byte offsets.
    pub fn bind<'a>(
        self,
        text: &'a str,
        start: usize,
        opt: ParsingOptions<'a>,
    ) -> Result<Document<'a>> {
        if text.len() > u32::MAX as usize {
            return Err(Error::NodesLimitReached);
        }
        let nodes = self.nodes.min(opt.nodes_limit as usize);
        build(text, opt, nodes, self.attributes, |ctx| {
            self.fill(ctx, start)
        })
    }

    fn fill(self, ctx: &mut Context<'_>, mut pos: usize) -> Result<()> {
        let text = ctx.doc.text;
        let mut stream = Stream::new(text);
        for Mark { kind, end } in self.marks {
            let end = end as usize;
            let range = pos..end;
            match kind {
                Kind::Start => ctx.token(Token::ElementStart("", &text[pos + 1..end], pos))?,
                Kind::Attribute(len) => {
                    let name = pos + 1;
                    let eq = name + len as usize;
                    let value = StrSpan::from_substr(text, eq + 2, end - 1);
                    tokenizer::is_xml_str(value.as_str(), eq + 2, &mut stream)?;
                    ctx.token(Token::Attribute(
                        name..end,
                        len.into(),
                        1,
                        "",
                        &text[name..eq],
                        value,
                    ))?;
                }
                Kind::Open => ctx.token(Token::ElementEnd(ElementEnd::Open, range))?,
                Kind::Empty => ctx.token(Token::ElementEnd(ElementEnd::Empty, range))?,
                Kind::Close => ctx.token(Token::ElementEnd(
                    ElementEnd::Close("", &text[pos + 2..end - 1]),
                    range,
                ))?,
                Kind::Newline => {
                    if ctx.parent_id.get() != 0 {
                        ctx.token(Token::Text("\n", range))?;
                    }
                }
                Kind::Content => {
                    let parent = ctx.parent_id;
                    let mut fragment = Stream::from_substr(&text[..end], range);
                    tokenizer::parse_content(&mut fragment, ctx)?;
                    if !fragment.at_end() || parent != ctx.parent_id {
                        return Err(Error::UnknownToken(ctx.doc.text_pos_at(pos)));
                    }
                }
            }
            pos = end;
        }
        if pos != text.len() {
            return Err(Error::UnexpectedEndOfStream);
        }
        Ok(())
    }
}
