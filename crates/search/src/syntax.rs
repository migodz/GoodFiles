//! What the search field understands, written as in Windows: `"exact words"`, `*`, `?`, `OR`,
//! `NOT`, parentheses, and conditions such as `ext:pdf`, `kind:picture`, `size:>10MB`,
//! `date:last week`, `in:D:\Projects` and `tag:urgent`. The Chinese names of the conditions and
//! of their values work as well, with either kind of colon. As in other tools, `|` means `OR`,
//! `-` and `!` before a word mean `NOT`, and a path such as `D:\Projects\report` looks for its
//! last part in its folder. Only `\` separates the folders of a relative path: `TCP/IP` is a name.

use crate::clock::Day;
use gf_contracts::FileKind;
use std::iter::Peekable;
use std::vec::IntoIter;

#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    All(Vec<Expression>),
    Any(Vec<Expression>),
    Not(Box<Expression>),
    /// Matched in every way there is, pinyin included.
    Words(String),
    /// Matched as written.
    Exact(String),
    /// With `*` or `?`.
    Pattern(String),
    Extension(String),
    Kinds(Vec<FileKind>),
    /// In bytes, both included.
    Size(u64, u64),
    /// Days, the second one not included.
    Modified(Option<Day>, Option<Day>),
    /// Below a folder with this path, or below folders whose name matches.
    In(String),
    Tag(String),
    /// One of the two and never both: the first one when there is such a tag or folder, and the
    /// second one otherwise. That can be several names, as in `a,b`, or the text itself, as in
    /// `标签：重点`.
    Listed(Box<Expression>, Box<Expression>),
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub expression: Expression,
    /// Conditions that are not understood, as typed. They have no effect.
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Token<'a> {
    Open,
    Close,
    Or,
    And,
    Not,
    Quoted(&'a str),
    Word(&'a str),
    /// Nothing while its value is not finished or not understood.
    Condition(Option<Expression>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Name,
    Extension,
    /// A kind or an extension.
    Type,
    Kind,
    Size,
    Date,
    In,
    Tag,
    /// Windows has these, but the index does not know such dates, or such texts.
    OtherDate,
    OtherText,
}

impl Key {
    /// The names that Windows has for its properties, and those that people use instead. What
    /// is not listed is searched for, such as `http:`.
    fn read(name: &str, colon: char) -> Option<Self> {
        /// They also begin names such as `标题：年度报告.docx`, with the colon of full width.
        const COMMON: [&str; 10] = [
            "修改",
            "格式",
            "目录",
            "路径",
            "创建",
            "内容",
            "作者",
            "标题",
            "所有者",
            "备注",
        ];
        if colon != ':' && COMMON.contains(&name) {
            return None;
        }
        Some(match &*name.to_lowercase() {
            "name" | "filename" | "名称" | "文件名" => Self::Name,
            "ext" | "fileext" | "extension" | "fileextension" | "suffix" | "扩展名"
            | "文件扩展名" | "后缀" | "后缀名" => Self::Extension,
            "type" | "itemtype" | "filetype" | "format" | "类型" | "文件类型" | "格式" => {
                Self::Type
            }
            "kind" | "种类" => Self::Kind,
            "size" | "filesize" | "大小" | "文件大小" => Self::Size,
            "date" | "modified" | "datemodified" | "日期" | "修改" | "修改日期" | "修改时间" => {
                Self::Date
            }
            "in" | "under" | "folder" | "folderpath" | "directory" | "path" | "location"
            | "位置" | "所在位置" | "文件夹" | "所在文件夹" | "文件夹路径" | "目录" | "路径" => {
                Self::In
            }
            "tag" | "tags" | "标签" | "标记" => Self::Tag,
            "created" | "datecreated" | "accessed" | "dateaccessed" | "datetaken" | "创建"
            | "创建日期" | "创建时间" | "访问日期" | "访问时间" | "拍摄日期" | "拍摄时间" => {
                Self::OtherDate
            }
            "content" | "contents" | "author" | "authors" | "title" | "owner" | "comment"
            | "comments" | "内容" | "作者" | "标题" | "所有者" | "备注" => {
                Self::OtherText
            }
            _ => return None,
        })
    }

    /// Whether commas separate values.
    fn is_list(self) -> bool {
        matches!(self, Self::Extension | Self::Type | Self::Kind)
    }

    /// Like a list, but the name of a tag or of a folder can also contain a comma.
    fn may_be_list(self) -> bool {
        matches!(self, Self::In | Self::Tag)
    }

    fn is_date(self) -> bool {
        matches!(self, Self::Date | Self::OtherDate)
    }

    /// The values in a text, as far as commas certainly separate them.
    fn values(self, text: &str) -> Vec<String> {
        match self.is_list() {
            true => split(text),
            false => vec![text.to_owned()],
        }
    }

    /// The conditions for the values in a text, see [`Key::condition`].
    fn conditions(self, text: &str, quoted: bool, today: Day) -> Vec<Option<Expression>> {
        let read = |value: &String| self.condition(value, today);
        let mut values = self.values(text);
        values.retain(|value| !is_unfinished(value));
        if quoted || !self.may_be_list() || values.is_empty() {
            return values.iter().map(read).collect();
        }
        let parts = split(text);
        let is_rooted = |value: &String| is_rooted(value);
        let condition = match &parts[..] {
            // Only commas.
            [] => return vec![],
            [part] => read(part),
            // Nobody adds the name of a folder to a whole path.
            [first, rest @ ..] if is_rooted(first) && !rest.iter().all(is_rooted) => {
                read(&values[0])
            }
            parts => {
                let parts = alternatives(parts.iter().filter_map(read).collect());
                let both = read(&values[0]).zip(parts);
                both.map(|(whole, parts)| Expression::Listed(whole.into(), parts.into()))
            }
        };
        vec![condition]
    }

    /// What one value stands for; nothing when it is not finished or makes no sense.
    fn condition(self, value: &str, today: Day) -> Option<Expression> {
        if value.trim().is_empty() {
            return None;
        }
        match self {
            Self::Name => pattern(value).or_else(|| Some(Expression::Words(value.to_owned()))),
            Self::Extension => extension(value),
            Self::Type => match kinds(value) {
                // `类型:pdf` is the extension, like that of any other format.
                Some(kinds) if kinds != [FileKind::Pdf] => Some(Expression::Kinds(kinds.to_vec())),
                // Extensions in other scripts do not exist.
                _ => extension(value).filter(|_| value.is_ascii()),
            },
            Self::Kind => match kinds(value) {
                Some(kinds) => Some(Expression::Kinds(kinds.to_vec())),
                None => extension(value).filter(|_| is_extension(value)),
            },
            Self::Size => size(value).map(|(least, most)| Expression::Size(least, most)),
            Self::Date | Self::OtherDate => {
                date(value, today).map(|(from, to)| Expression::Modified(from, to))
            }
            Self::OtherText => None,
            Self::In => {
                let drive = drive(value).map(|(letter, rest)| format!("{letter}:{rest}"));
                let value = drive.as_deref().unwrap_or(value);
                let folders = match !is_rooted(value) && value.contains(SEPARATORS) {
                    true => folders(value, &SEPARATORS),
                    false => vec![],
                };
                (!folders.is_empty())
                    .then(|| group(folders))
                    .or_else(|| Some(Expression::In(value.to_owned())))
            }
            Self::Tag => {
                let name = value.trim_start_matches('#');
                (!name.is_empty()).then(|| Expression::Tag(name.to_owned()))
            }
        }
    }

    /// Whether a word after `key: ` must be meant as the value. In `会议 日期: 待定` it is not,
    /// and folders, tags and unknown extensions could be any word.
    fn is_value(self, word: &str, today: Day) -> bool {
        match self {
            Self::Name | Self::Tag | Self::OtherText => false,
            Self::In => is_absolute(word),
            Self::Extension => is_extension(word),
            Self::Type => kinds(word).is_some() || is_extension(word),
            Self::Kind | Self::Size | Self::Date | Self::OtherDate => {
                is_unfinished(word) || self.condition(word, today).is_some()
            }
        }
    }
}

/// Whether a text cannot be meant as another word.
fn is_extension(text: &str) -> bool {
    text.starts_with(['.', '*']) || FileKind::of_extension(text) != FileKind::Other
}

/// Whether what follows `扩展名：` is rather a title, as in `扩展名：说明.docx`.
fn is_title(condition: &Expression) -> bool {
    match condition {
        Expression::Extension(text) => !text.is_ascii(),
        Expression::Pattern(text) => {
            let name = text.trim_start_matches("*.");
            let is_double = name.starts_with("tar.") || name.contains(WILDCARDS);
            !name.is_ascii() || name.contains('.') && !is_double
        }
        _ => false,
    }
}

/// Nothing but signs that a value can begin with, as in `size:>`.
fn is_unfinished(value: &str) -> bool {
    let sign = |c: char| c.is_whitespace() || "<>=≤≥《》＜＞＝.*#~～".contains(c);
    value.chars().all(sign)
}

/// Never fails: words that mean nothing special are searched for, and conditions that are not
/// understood are left out and listed.
pub fn parse(text: &str, today: Day) -> Parsed {
    let (tokens, ignored) = Tokens::read(text, today);
    let mut tokens = tokens.into_iter().peekable();
    let mut parts = vec![];
    while tokens.peek().is_some() {
        match any(&mut tokens, 0) {
            Some(expression) => parts.push(expression),
            // A closing parenthesis too many.
            None => drop(tokens.next()),
        }
    }
    Parsed {
        expression: group(parts),
        ignored,
    }
}

fn group(mut all: Vec<Expression>) -> Expression {
    if all.len() == 1 {
        return all.remove(0);
    }
    Expression::All(all)
}

/// One of these, nothing when there are none.
fn alternatives(mut parts: Vec<Expression>) -> Option<Expression> {
    match parts.len() {
        0 | 1 => parts.pop(),
        _ => Some(Expression::Any(parts)),
    }
}

type Input<'a> = Peekable<IntoIter<Token<'a>>>;

/// Deeper parentheses are left out.
const DEEPEST: usize = 50;

/// Parts between which `OR` stands. It binds less than the space between two words.
fn any(tokens: &mut Input, depth: usize) -> Option<Expression> {
    let mut parts = vec![];
    loop {
        parts.extend(all(tokens, depth));
        if tokens.next_if_eq(&Token::Or).is_none() {
            break;
        }
    }
    alternatives(parts)
}

fn all(tokens: &mut Input, depth: usize) -> Option<Expression> {
    let mut parts: Vec<Expression> = vec![];
    let mut negated = false;
    while let Some(token) = tokens.next_if(|token| !matches!(token, Token::Close | Token::Or)) {
        let found: Vec<Expression> = match token {
            Token::And | Token::Close | Token::Or => continue,
            Token::Not => {
                negated = !negated;
                continue;
            }
            Token::Open if depth == DEEPEST => continue,
            Token::Open => {
                let inner = any(tokens, depth + 1);
                tokens.next_if_eq(&Token::Close);
                inner.into_iter().collect()
            }
            Token::Quoted(text) if text.trim().is_empty() => vec![],
            Token::Quoted(text) => match path(text) {
                Some((mut found, name)) => {
                    found.extend(whole(name));
                    found
                }
                None => vec![Expression::Exact(text.to_owned())],
            },
            Token::Word(first) => {
                // Read together, because the names in a path can contain spaces.
                let mut run = vec![first];
                while let Some(Token::Word(word)) =
                    tokens.next_if(|token| matches!(token, Token::Word(_)))
                {
                    run.push(word);
                }
                words(&run, negated, &mut parts);
                negated = false;
                continue;
            }
            Token::Condition(condition) => condition.into_iter().collect(),
        };
        add(found, negated, &mut parts);
        negated = false;
    }
    (!parts.is_empty()).then(|| group(parts))
}

fn add(found: Vec<Expression>, negated: bool, parts: &mut Vec<Expression>) {
    if !negated {
        parts.extend(found);
    } else if !found.is_empty() {
        parts.push(Expression::Not(Box::new(as_written(group(found)))));
    }
}

/// Without the names that only sound or look similar: nobody wants to miss those.
fn as_written(expression: Expression) -> Expression {
    let all = |parts: Vec<Expression>| parts.into_iter().map(as_written).collect();
    match expression {
        Expression::All(parts) => Expression::All(all(parts)),
        Expression::Any(parts) => Expression::Any(all(parts)),
        Expression::Not(part) => Expression::Not(as_written(*part).into()),
        Expression::Listed(one, other) => {
            Expression::Listed(as_written(*one).into(), as_written(*other).into())
        }
        Expression::Words(text) => group(text.split_whitespace().filter_map(whole).collect()),
        other => other,
    }
}

/// Words without anything between them. Only the first name or path is `negated`.
fn words(run: &[&str], mut negated: bool, parts: &mut Vec<Expression>) {
    let mut rest = run;
    while let Some(first) = rest.first() {
        // A path goes on until something begins that cannot be a part of it.
        let ends = |word: &&str| is_plain(word) || is_absolute(word);
        let end = match is_plain(first) {
            true => None,
            false => rest[1..].iter().position(ends).map(|at| at + 1),
        };
        let end = end.unwrap_or(if is_plain(first) { 1 } else { rest.len() });
        let (mut names, after) = rest.split_at(end);
        rest = after;
        let separators = separators(first);
        if let Some(last) = names.iter().rposition(|word| word.contains(separators))
            && let Some((mut found, name)) = path(&names[..=last].join(" "))
        {
            names = &names[last + 1..];
            if negated {
                found.extend(whole(name));
                add(found, true, parts);
                negated = false;
            } else {
                parts.extend(found);
                word(name, parts);
            }
        }
        for name in names {
            match negated {
                true => add(whole(name).into_iter().collect(), true, parts),
                false => word(name, parts),
            }
            negated = false;
        }
    }
}

fn word(text: &str, parts: &mut Vec<Expression>) {
    if text.is_empty() {
        return;
    }
    if let Some(pattern) = pattern(text) {
        parts.push(pattern);
    } else if let Some(Expression::Words(before)) = parts.last_mut() {
        // Words belong together: `年度 报告` is also `年度报告`.
        before.push(' ');
        before.push_str(text);
    } else {
        parts.push(Expression::Words(text.to_owned()));
    }
}

/// A name that is not matched loosely.
fn whole(name: &str) -> Option<Expression> {
    if name.is_empty() {
        return None;
    }
    pattern(name).or_else(|| {
        Some(without_slash(name, |name| {
            Expression::Exact(name.to_owned())
        }))
    })
}

/// No name contains `/`, so those with another sign in its place are meant, as for words.
fn without_slash(text: &str, read: impl Fn(&str) -> Expression) -> Expression {
    let name = text.trim_matches('/');
    if !name.contains('/') {
        return read(if name.is_empty() { text } else { name });
    }
    // The first one is of full width.
    let signs = ["／", "-", "_", " ", ""].into_iter();
    Expression::Any(signs.map(|sign| read(&name.replace('/', sign))).collect())
}

/// Those of full width are part of many Chinese names, which cannot contain these.
const WILDCARDS: [char; 2] = ['*', '?'];

/// One pattern, or several as in `*.jpg;*.png`.
fn pattern(text: &str) -> Option<Expression> {
    if !text.contains(WILDCARDS) {
        return None;
    }
    let read = |text| without_slash(text, |text| Expression::Pattern(text.to_owned()));
    let list = text.split([';', '；']).filter(|part| !part.is_empty());
    if !list.clone().all(|part| part.contains(WILDCARDS)) {
        return Some(read(text));
    }
    // While the second one is typed, its `*` must not find everything.
    let finished = |part: &&str| part.chars().any(|c| c != '.' && !WILDCARDS.contains(&c));
    let patterns = list.filter(finished);
    let patterns = patterns.map(read);
    alternatives(patterns.collect()).or_else(|| Some(read(text)))
}

/// The condition for a value such as `pdf`, `.pdf`, `*.pdf` or `tar.gz`.
pub fn extension(value: &str) -> Option<Expression> {
    let value = value.trim_start_matches('*').trim_matches('.');
    if value.is_empty() {
        return None;
    }
    // What stands after the last dot of a name is never `tar.gz`.
    if value.contains('.') || value.contains(WILDCARDS) {
        return Some(Expression::Pattern(format!("*.{value}")));
    }
    Some(Expression::Extension(value.to_owned()))
}

const SEPARATORS: [char; 2] = ['\\', '/'];

/// The letter of `D:\工作` and what follows the colon, which may come from a Chinese keyboard.
fn drive(text: &str) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    chars.next().filter(|c| [':', '：'].contains(c))?;
    let rest = chars.as_str();
    rest.starts_with(SEPARATORS).then_some((letter, rest))
}

fn is_unc(text: &str) -> bool {
    text.starts_with(r"\\") || text.starts_with("//")
}

fn is_absolute(text: &str) -> bool {
    drive(text).is_some() || is_unc(text)
}

/// Whether the value of `in:` does not begin with the name of a folder.
fn is_rooted(text: &str) -> bool {
    text.starts_with(SEPARATORS) || text.contains(':') || is_absolute(text)
}

/// In a name such as `TCP/IP`, `/` is a sign like others.
fn separators(text: &str) -> &'static [char] {
    match is_absolute(text) {
        true => &SEPARATORS,
        false => &SEPARATORS[..1],
    }
}

/// Not a part of a path, whatever stands around it: `/` and `http://…`.
fn is_plain(text: &str) -> bool {
    drive(text).is_none() && (text.trim_matches(SEPARATORS).is_empty() || text.contains(':'))
}

/// The folders of a path and its last part, which is empty after a separator at the end.
fn path(text: &str) -> Option<(Vec<Expression>, &str)> {
    if is_plain(text) {
        return None;
    }
    let separators = separators(text);
    let end = text.rfind(separators)?;
    let name = text[end + 1..].trim();
    let folder = text[..end].trim_end_matches(separators);
    if let Some((letter, rest)) = drive(text) {
        let below = rest[..rest.rfind(SEPARATORS)?].trim_end_matches(SEPARATORS);
        // The separator belongs to the root itself.
        let below = if below.is_empty() { &rest[..1] } else { below };
        return Some((vec![Expression::In(format!("{letter}:{below}"))], name));
    }
    if is_unc(text) {
        // A server is no folder, and the name of the share may not be typed to its end.
        let (server, share) = folder.get(2..)?.split_once(SEPARATORS)?;
        let complete = !server.is_empty() && !share.is_empty();
        return complete.then(|| (vec![Expression::In(folder.to_owned())], name));
    }
    (!folder.is_empty()).then(|| (folders(folder, separators), name))
}

/// Each part of a relative path. Those that every folder matches, as in `**/`, are left out.
fn folders(path: &str, separators: &[char]) -> Vec<Expression> {
    path.split(separators)
        .map(|name| name.replace(['*', '?', '/'], " ").trim().to_owned())
        .filter(|name| !name.chars().all(|c| c == '.'))
        .map(Expression::In)
        .collect()
}

struct Tokens<'a> {
    text: &'a str,
    rest: &'a str,
    today: Day,
    tokens: Vec<Token<'a>>,
    ignored: Vec<String>,
}

/// With which quotes begin. The Chinese keyboard may begin with a closing one.
const QUOTES: [char; 4] = ['"', '“', '”', '「'];
/// No file name contains the first one.
const BARS: [char; 2] = ['|', '｜'];
const SIGNS: [char; 4] = ['-', '－', '!', '！'];
const NOT_IN_NAMES: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
const COMMAS: [char; 5] = [',', '，', '、', ';', '；'];

impl<'a> Tokens<'a> {
    /// The tokens, and the conditions that are not understood.
    fn read(text: &'a str, today: Day) -> (Vec<Token<'a>>, Vec<String>) {
        let mut reader = Self {
            text,
            rest: text,
            today,
            tokens: vec![],
            ignored: vec![],
        };
        while reader.next() {}
        (reader.tokens, reader.ignored)
    }

    fn next(&mut self) -> bool {
        self.rest = self.rest.trim_start();
        let Some(first) = self.rest.chars().next() else {
            return false;
        };
        let token = match first {
            '(' | '（' => match self.bracketed_name() {
                Some(name) => Token::Word(name),
                None => {
                    self.skip(first);
                    Token::Open
                }
            },
            ')' | '）' => {
                self.skip(first);
                Token::Close
            }
            _ if BARS.contains(&first) => {
                self.skip(first);
                Token::Or
            }
            _ if QUOTES.contains(&first) => Token::Quoted(self.quoted()),
            _ if SIGNS.contains(&first) && self.excludes() => {
                self.skip(first);
                Token::Not
            }
            _ => match self.condition() {
                Some(condition) => condition,
                None => match self.word() {
                    "OR" => Token::Or,
                    "AND" => Token::And,
                    "NOT" => Token::Not,
                    word => Token::Word(word),
                },
            },
        };
        self.tokens.push(token);
        true
    }

    fn skip(&mut self, c: char) {
        self.rest = &self.rest[c.len_utf8()..];
    }

    fn take(&mut self, end: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    /// Whether the sign that follows means `NOT`. In `a-b`, `"a"-b` and `a - b` it does not.
    fn excludes(&self) -> bool {
        let mut before = self.text[..self.text.len() - self.rest.len()].chars();
        let starts = before
            .next_back()
            .is_none_or(|c| c.is_whitespace() || ['(', '（'].contains(&c) || BARS.contains(&c));
        let no_text = |c: char| {
            c.is_whitespace() || [')', '）'].contains(&c) || SIGNS.contains(&c) || BARS.contains(&c)
        };
        // At the end of the text the word is about to be typed.
        starts && self.rest.chars().nth(1).is_none_or(|c| !no_text(c))
    }

    /// Up to the closing quote, or to the end while it is not typed yet.
    fn quoted(&mut self) -> &'a str {
        let mut chars = self.rest.chars();
        let closing: &[char] = match chars.next() {
            Some('「') => &['」'],
            _ => &QUOTES[..3],
        };
        self.rest = chars.as_str();
        let end = self.rest.find(closing).unwrap_or(self.rest.len());
        let text = self.take(end);
        let mut chars = self.rest.chars();
        chars.next();
        self.rest = chars.as_str();
        text
    }

    /// A parenthesis inside belongs to a name such as `报告(1)`.
    fn word(&mut self) -> &'a str {
        let mut open = 0;
        let end = self.rest.find(|c: char| {
            match c {
                '(' | '（' => open += 1,
                ')' | '）' if open == 0 => return true,
                ')' | '）' => open -= 1,
                _ => {}
            }
            c.is_whitespace() || QUOTES.contains(&c) || BARS.contains(&c)
        });
        self.take(end.unwrap_or(self.rest.len()))
    }

    /// The parenthesis in `D:\Program Files (x86)\App`: after a word, and before a separator.
    fn bracketed_name(&mut self) -> Option<&'a str> {
        let Some(Token::Word(_)) = self.tokens.last() else {
            return None;
        };
        // Each search ends at the next parenthesis, so that none is looked at again and again.
        let ends = |c: char| {
            ['(', '（', ')', '）', ':', '：'].contains(&c)
                || QUOTES.contains(&c)
                || BARS.contains(&c)
        };
        let start = self.rest;
        let inner = start.strip_prefix(['(', '（'])?;
        let (inside, after) = inner.split_at(inner.find(ends)?);
        let after = after.strip_prefix([')', '）'])?;
        let next = after.find(|c| ends(c) || SEPARATORS.contains(&c))?;
        if !after[next..].starts_with(SEPARATORS) || inside.contains(" OR ") {
            return None;
        }
        self.rest = after;
        self.word();
        Some(&start[..start.len() - self.rest.len()])
    }

    fn condition(&mut self) -> Option<Token<'a>> {
        /// Longer than all names of conditions.
        const LONGEST: usize = 16;
        const OPENING: [char; 2] = ['(', '（'];
        const CLOSING: [char; 2] = [')', '）'];
        let typed = self.rest;
        let mut start = typed.char_indices().take(LONGEST);
        let end = start.find_map(|(at, c)| [':', '：'].contains(&c).then_some(at))?;
        let colon = typed[end..].chars().next()?;
        // After `-` nobody means a part of a name: `-作者： 草稿`, `-(标签： 草稿)`.
        let negated = matches!(
            self.tokens[..],
            [.., Token::Not] | [.., Token::Not, Token::Open]
        );
        let spaced = typed[end + colon.len_utf8()..].starts_with(char::is_whitespace);
        let key = match negated && spaced {
            true => Key::read(&typed[..end], ':')?,
            false => Key::read(&typed[..end], colon)?,
        };
        // Windows allows the one of full width in names, so these are read as text when they make
        // no sense as a condition.
        let in_name = colon != ':';
        self.take(end);
        self.skip(colon);
        let after = self.rest;
        self.rest = after.trim_start();
        let first = self.rest.chars().next();
        let list = first.is_some_and(|c| OPENING.contains(&c));
        let mut conditions = match first {
            Some(open) if list => {
                self.skip(open);
                let end = match in_name {
                    // Ends soon, because what is left will be read again.
                    true => self.rest.find([OPENING, CLOSING].as_flattened()),
                    false => self.rest.find(CLOSING),
                };
                let list = self.take(end.unwrap_or(self.rest.len()));
                if let Some(end) = self.rest.chars().next() {
                    self.skip(end);
                }
                let list = list.replace(" OR ", ";");
                let list = match key.is_list() {
                    true => list.replace(' ', ";"),
                    false => list,
                };
                let values = split(&list).into_iter();
                values
                    .flat_map(|value| key.conditions(&value, true, self.today))
                    .collect()
            }
            Some(c) if QUOTES.contains(&c) => key.conditions(self.quoted(), true, self.today),
            _ => {
                let value = self.value(key, spaced);
                let values = key.values(value);
                if spaced && !values.iter().all(|word| key.is_value(word, self.today)) {
                    // What follows `-标签： ` is excluded, also after this colon.
                    let is_text = in_name && !negated;
                    self.rest = if is_text { typed } else { after };
                    return (!is_text).then(|| self.no_condition());
                }
                key.conditions(value, false, self.today)
            }
        };
        while let Some(more) = self.more_conditions(key) {
            conditions.extend(more);
        }
        let is_titled =
            matches!(key, Key::Extension | Key::Type) && conditions.iter().flatten().any(is_title);
        let is_text = in_name && !(negated && spaced);
        if is_text && (conditions.contains(&None) || is_titled) {
            self.rest = typed;
            return None;
        }
        let unknown = conditions.contains(&None) || key == Key::OtherDate && !conditions.is_empty();
        let whole = typed[..typed.len() - self.rest.len()].trim_end();
        if unknown && spaced && !list && key != Key::OtherDate {
            // Words in quotes that are no value are searched for.
            self.rest = after;
            return Some(self.no_condition());
        }
        if unknown {
            self.ignored.push(whole.to_owned());
        }
        if key == Key::OtherDate {
            conditions.clear();
        }
        let condition = alternatives(conditions.into_iter().flatten().collect());
        // Whether there is such a tag or folder is not known here.
        let is_name = in_name && key.may_be_list() && !whole.contains(NOT_IN_NAMES);
        Some(Token::Condition(condition.map(|condition| match is_name {
            true => {
                let text = Expression::Words(whole.to_owned());
                Expression::Listed(condition.into(), text.into())
            }
            false => condition,
        })))
    }

    /// For the name of a condition before words that are searched for. In `-tag: draft` these are
    /// still excluded.
    fn no_condition(&mut self) -> Token<'a> {
        match self.tokens.pop_if(|token| matches!(token, Token::Not)) {
            Some(not) => not,
            None => Token::Condition(None),
        }
    }

    fn value(&mut self, key: Key, spaced: bool) -> &'a str {
        match key == Key::Size || key.is_date() {
            true => self.longest_value(key, spaced),
            false => self.word(),
        }
    }

    /// Another value of the same condition: `kind:图片|视频`, `tag:"to do",urgent`.
    fn more_conditions(&mut self, key: Key) -> Option<Vec<Option<Expression>>> {
        let start = self.rest;
        let first = start.chars().next()?;
        if BARS.contains(&first) {
            self.skip(first);
            if key.may_be_list() && self.rest.starts_with(QUOTES) {
                return Some(key.conditions(self.quoted(), true, self.today));
            }
            let text = self.value(key, true);
            let values = key.values(text);
            // Any other word can be the name of a tag or folder.
            let is_name = key.may_be_list()
                && !text.contains(NOT_IN_NAMES)
                && !text.contains('：')
                && !text.starts_with(SIGNS)
                && !text.starts_with(['(', '（']);
            let is_value = |value: &String| {
                !is_unfinished(value) && (is_name || key.is_value(value, self.today))
            };
            if values.is_empty() || !values.iter().all(is_value) {
                // `kind:图片|报告`
                self.rest = start;
                return None;
            }
            return Some(key.conditions(text, false, self.today));
        }
        if !key.is_list() && !key.may_be_list() {
            return None;
        }
        let before = self.text[..self.text.len() - start.len()].chars();
        let quoted = QUOTES.contains(&first) && before.last().is_some_and(|c| COMMAS.contains(&c));
        let text = match quoted {
            true => self.quoted(),
            false if COMMAS.contains(&first) => self.word(),
            false => return None,
        };
        Some(key.conditions(text, quoted, self.today))
    }

    /// As many words as make sense together, as in `last 7 days` and `> 1 MB`. When none does, one
    /// word and the numbers after it.
    fn longest_value(&mut self, key: Key, spaced: bool) -> &'a str {
        /// As in `2026 年 1 月 .. 2026 年 3 月`.
        const MOST: usize = 9;
        let start = self.rest;
        let first = self.word().len();
        let mut longest = None;
        let mut end = first;
        for _ in 0..MOST {
            let value = &start[..end];
            // The sign in `date:2026 - 报告` is not a part of the date.
            if !value.ends_with(" -") && key.condition(value, self.today).is_some() {
                longest = Some(end);
            }
            self.rest = self.rest.trim_start();
            let mut next = self.rest.chars();
            let excluded = next.next().is_some_and(|c| SIGNS.contains(&c))
                && next.next().is_some_and(|c| !c.is_whitespace());
            let word = self.word();
            // The next condition is no part of this one.
            let ends = word.is_empty() || word.contains([':', '：']);
            if excluded || ends || ["OR", "AND", "NOT"].contains(&word) {
                break;
            }
            end = start.len() - self.rest.len();
        }
        // `Feb 30` is not February and a number to look for.
        let cut = longest.is_some_and(|end| {
            let digit = |c: char| c.is_ascii_digit();
            let month = start[..end].split_whitespace().last();
            let month = month.is_some_and(|word| month_number(&word.to_lowercase()).is_some());
            key.is_date() && month && start[end..].trim_start().starts_with(digit)
        });
        if let Some(end) = longest.filter(|_| !cut) {
            // While `5MB or more` is typed, `or` is not a word to look for.
            self.rest = &start[end..];
            if begins_with_or(self.rest) || begins_other_end(&start[..end], self.rest) {
                self.rest = "";
            }
            return &start[..end];
        }
        // The same for the `7` of `last 7 days`.
        let begins = match key.is_date() {
            true => begins_recent_days,
            false => begins_comparison,
        };
        if !spaced && self.rest.is_empty() && begins(start) {
            return start;
        }
        self.rest = &start[first..];
        loop {
            let before = self.rest;
            self.rest = before.trim_start();
            let word = self.word();
            if word.is_empty() || !belongs_to_value(word) {
                self.rest = before;
                return &start[..start.len() - before.len()];
            }
        }
    }
}

/// Whether a word after one that is not understood is a part of the same value, as in
/// `next week` and `about 10 MB`.
fn belongs_to_value(word: &str) -> bool {
    const UNITS: &str = "day days week weeks month months year years ago kb mb gb tb";
    let word = word.to_lowercase();
    word.starts_with(|c: char| c.is_ascii_digit())
        || UNITS.split(' ').any(|unit| unit == word)
        || month_number(&word).is_some()
        || weekday(&word).is_some()
}

fn split(list: &str) -> Vec<String> {
    let is_quote = |c: char| QUOTES.contains(&c) || c == '」';
    let values = list.split(|c: char| COMMAS.contains(&c) || BARS.contains(&c));
    values
        .map(|value| value.trim().trim_matches(is_quote).to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

fn kinds(name: &str) -> Option<&'static [FileKind]> {
    use FileKind as Kind;
    let name = name.to_lowercase();
    // `kind:=document` is how Windows writes it.
    let name = name.trim_start_matches(['=', '＝']).trim();
    // `图片文件` is the same as `图片`.
    let short = name.strip_suffix("文件").filter(|name| !name.is_empty());
    Some(match short.unwrap_or(name) {
        "folder" | "folders" | "directory" | "directories" | "文件夹" | "目录" => {
            &[Kind::Folder]
        }
        "file" | "files" | "文件" => &[
            Kind::Other,
            Kind::Image,
            Kind::Video,
            Kind::Audio,
            Kind::Document,
            Kind::Spreadsheet,
            Kind::Presentation,
            Kind::Pdf,
            Kind::Text,
            Kind::Code,
            Kind::Archive,
            Kind::Font,
            Kind::Design,
            Kind::Application,
            Kind::Shortcut,
        ],
        // As in Windows, where it includes everything that is written.
        "document" | "documents" | "doc" | "docs" | "文档" => &[
            Kind::Document,
            Kind::Spreadsheet,
            Kind::Presentation,
            Kind::Pdf,
            Kind::Text,
        ],
        "word" => &[Kind::Document],
        "picture" | "pictures" | "pic" | "pics" | "image" | "images" | "photo" | "photos"
        | "图片" | "照片" | "相片" | "图像" => &[Kind::Image],
        "video" | "videos" | "movie" | "movies" | "视频" | "影片" | "电影" => &[Kind::Video],
        "music" | "audio" | "sound" | "sounds" | "song" | "songs" | "音乐" | "音频" | "声音"
        | "歌曲" | "录音" => &[Kind::Audio],
        "media" | "媒体" | "多媒体" | "音视频" | "影音" | "音频和视频" => {
            &[Kind::Video, Kind::Audio]
        }
        "spreadsheet" | "spreadsheets" | "sheet" | "sheets" | "excel" | "表格" | "电子表格"
        | "工作表" => &[Kind::Spreadsheet],
        "presentation" | "presentations" | "slides" | "powerpoint" | "ppt" | "演示"
        | "演示文稿" | "幻灯片" => &[Kind::Presentation],
        "pdf" => &[Kind::Pdf],
        "text" | "文本" | "纯文本" => &[Kind::Text],
        "code" | "source" | "代码" | "源代码" | "源码" => &[Kind::Code],
        "archive" | "archives" | "compressed" | "zip" | "压缩" | "压缩包" | "归档" => {
            &[Kind::Archive]
        }
        "font" | "fonts" | "字体" => &[Kind::Font],
        "design" | "designs" | "设计" | "设计稿" => &[Kind::Design],
        "program" | "programs" | "app" | "apps" | "application" | "applications" | "software"
        | "executable" | "exe" | "程序" | "应用" | "应用程序" | "软件" | "可执行" | "安装包" => {
            &[Kind::Application]
        }
        "link" | "links" | "shortcut" | "shortcuts" | "快捷方式" | "链接" => {
            &[Kind::Shortcut]
        }
        "other" | "others" | "其他" | "其它" => &[Kind::Other],
        _ => return None,
    })
}

/// How a value is compared.
enum Limit<T> {
    At(T),
    /// From the start of the first to the end of the second.
    Between(Option<T>, Option<T>),
    From(T),
    After(T),
    UpTo(T),
    Before(T),
}

/// What can stand before a value, what can stand after it, and what that means.
type Operator<T> = (&'static str, &'static str, fn(T) -> Limit<T>);

const FROM: &str = ">=|≥|》=|＞＝|大于等于|大于或等于|至少|不小于|不少于|不低于|since|at least|\
                    no less than|not less than|greater than or equal to";
const UP_TO: &str = "<=|≤|《=|＜＝|小于等于|小于或等于|至多|最多|不超过|不大于|截止到|截至|截止|\
                     until|at most|up to|no more than|not more than|less than or equal to";
const AFTER: &str = ">|＞|》|大于|超过|晚于|after|over|more than|greater than|larger than";
const BEFORE: &str = "<|＜|《|小于|不到|早于|before|under|less than|smaller than";
const OR_MORE: &str = "or more|or larger|or greater|or bigger|or above|or later|or newer";
const OR_LESS: &str = "or less|or smaller|or below|or under|or earlier|or older";

/// Before the first end of a range.
const STARTS: [&str; 4] = ["from ", "between ", "从", "自"];

/// Whether a text can still become `less than 1MB`.
fn begins_comparison(text: &str) -> bool {
    let text = text.trim_end().to_lowercase();
    let signs = [FROM, UP_TO, AFTER, BEFORE].map(|signs| signs.split('|'));
    let mut signs = signs.into_iter().flatten();
    signs.any(|sign| sign.contains(' ') && sign.starts_with(&text))
}

/// Whether what follows a value can still become `or more`.
fn begins_with_or(text: &str) -> bool {
    // `OR` is an operator.
    let text = text.trim();
    let mut signs = OR_MORE.split('|').chain(OR_LESS.split('|'));
    !text.is_empty() && signs.any(|sign| sign.starts_with(text))
}

/// The same for `Nov to Dec` and `between Jan and Feb`.
fn begins_other_end(value: &str, text: &str) -> bool {
    let start = value.get(..8).unwrap_or_default();
    let is_between = start.eq_ignore_ascii_case("between ");
    let (sign, text) = (if is_between { "and" } else { "to" }, text.trim());
    // In Chinese there are other signs, and a range has both ends.
    !text.is_empty() && sign.starts_with(text) && value.is_ascii() && {
        let value = value.to_lowercase();
        let signs = ["..", "~", " to ", " and ", " - "];
        !signs.iter().any(|sign| value.contains(sign))
    }
}

/// `value` is in lower case.
fn limit<'a, T>(value: &'a str, read: impl Fn(&'a str) -> Option<T>) -> Option<Limit<T>> {
    let read = |text: &'a str| read(text.trim());
    let value = value.trim();
    let start = STARTS.iter().find_map(|sign| value.strip_prefix(sign));
    let value = start.unwrap_or(value).trim();
    // One end can be left out.
    let mut signs = ["..", "~", "～"].iter();
    if let Some((from, to)) = signs.find_map(|sign| value.split_once(sign)) {
        let end = |text: &'a str| match text.trim() {
            "" => Some(None),
            text => read(text).map(Some),
        };
        return match (end(from)?, end(to)?) {
            (None, None) => None,
            (from, to) => Some(Limit::Between(from, to)),
        };
    }
    let mut signs = ["=", "＝", "等于", "in ", "on "].iter();
    let single = signs.find_map(|sign| value.strip_prefix(sign));
    if let Some(value) = read(single.unwrap_or(value)) {
        return Some(match start {
            Some(_) => Limit::From(value),
            None => Limit::At(value),
        });
    }
    let operators: [Operator<T>; 6] = [
        (FROM, "以上|以来|以后|之后|后|起|+|＋", Limit::From),
        ("", OR_MORE, Limit::From),
        (UP_TO, "以下|以内", Limit::UpTo),
        ("", OR_LESS, Limit::UpTo),
        (AFTER, "", Limit::After),
        (BEFORE, "以前|之前|前", Limit::Before),
    ];
    for (before, after, limit) in operators {
        let signs = |signs: &'static str| signs.split('|').filter(|sign| !sign.is_empty());
        let (mut before, mut after) = (signs(before), signs(after));
        let rest = before.find_map(|sign| value.strip_prefix(sign));
        let rest = rest.or_else(|| after.find_map(|sign| value.strip_suffix(sign)));
        if let Some(value) = rest.and_then(read) {
            return Some(limit(value));
        }
    }
    // A date contains some of these itself, but not only once.
    let mut signs = ["至", "到", " to ", " and ", " - ", "-", "－"].iter();
    signs.find_map(|sign| {
        let (from, to) = value.split_once(sign)?;
        let ends = (read(from)?, read(to).filter(|_| !to.contains(sign))?);
        Some(Limit::Between(Some(ends.0), Some(ends.1)))
    })
}

/// Least and greatest size that a text such as `10MB` or `large` means.
fn size(value: &str) -> Option<(u64, u64)> {
    const MOST: u64 = u64::MAX;
    let value = value.to_lowercase();
    // `1-5MB` is `1MB-5MB`.
    let unit = &value[value.trim_end_matches(char::is_alphabetic).len()..];
    let read = |text: &str| one_size(&format!("{text}{unit}")).or_else(|| one_size(text));
    Some(match limit(&value, read)? {
        Limit::At(size) => (size.least, size.most),
        Limit::Between(Some(from), Some(to)) if from.value.0 > to.value.1 => {
            (to.value.0, from.value.1)
        }
        Limit::Between(from, to) => (
            from.map_or(0, |size| size.value.0),
            to.map_or(MOST, |size| size.value.1),
        ),
        Limit::From(size) => (size.value.0, MOST),
        Limit::After(size) => (size.value.1.saturating_add(1), MOST),
        Limit::UpTo(size) => (0, size.value.1),
        // Nothing is smaller than an empty file.
        Limit::Before(size) if size.value.0 == 0 => (MOST, 0),
        Limit::Before(size) => (0, size.value.0 - 1),
    })
}

struct Size {
    /// What was written: one number, or the ends of a named range.
    value: (u64, u64),
    /// What is shown as this number, because sizes are shown rounded.
    least: u64,
    most: u64,
}

fn one_size(text: &str) -> Option<Size> {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    // As in Windows.
    let named = match text {
        "empty" | "空" => Some((0, 0)),
        "tiny" | "极小" | "微小" => Some((1, 16 * KB)),
        "small" | "小" => Some((16 * KB + 1, MB)),
        "medium" | "中" | "中等" => Some((MB + 1, 128 * MB)),
        "large" | "大" => Some((128 * MB + 1, GB)),
        "huge" | "很大" | "特大" => Some((GB + 1, 4 * GB)),
        "gigantic" | "巨大" | "极大" => Some((4 * GB + 1, u64::MAX)),
        _ => None,
    };
    if let Some((least, most)) = named {
        return Some(Size {
            value: (least, most),
            least,
            most,
        });
    }
    let digits = text.trim_end_matches(char::is_alphabetic);
    let unit: f64 = match &text[digits.len()..] {
        "" | "b" | "byte" | "bytes" | "字节" => 1.0,
        "k" | "kb" | "kib" | "千" | "千字节" => KB as f64,
        "m" | "mb" | "mib" | "兆" | "兆字节" => MB as f64,
        "g" | "gb" | "gib" | "千兆" | "吉字节" => GB as f64,
        "t" | "tb" | "tib" | "太字节" => GB as f64 * 1024.0,
        _ => return None,
    };
    let digits = digits.trim();
    let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let number: f64 = digits.parse().ok().filter(|_| plain)?;
    let decimals = digits.split_once('.').map_or(0, |(_, after)| after.len());
    let half = unit / 10_f64.powi(decimals.min(9) as i32) / 2.0;
    let value = (number * unit).round() as u64;
    let rounded = unit > 1.0;
    Some(Size {
        value: (value, value),
        least: if rounded {
            (number * unit - half).ceil().max(0.0) as u64
        } else {
            value
        },
        most: if rounded {
            ((number * unit + half).ceil() as u64 - 1).max(value)
        } else {
            value
        },
    })
}

/// First day, and the day after the last one.
fn date(value: &str, today: Day) -> Option<(Option<Day>, Option<Day>)> {
    let mut value = with_digits(&value.to_lowercase()).replace("月份", "月");
    // `三天以前` is before the day `三天前`.
    let mut before = ["以前", "之前"].iter();
    if let Some(rest) = before.find_map(|end| value.strip_suffix(end))
        && days(rest, today).is_none()
    {
        value = format!("{rest}前以前");
    }
    // `5 days or older` is `5 days ago or older`.
    for end in [" or older", " or newer"] {
        if let Some(rest) = value.strip_suffix(end)
            && days(rest, today).is_none()
        {
            value = format!("{rest} ago{end}");
        }
    }
    let start = STARTS.iter().find_map(|sign| value.strip_prefix(sign));
    let value = with_units(start.unwrap_or(&value), today).unwrap_or(value);
    let read = |text| days(text, today).map(|days| (days, text));
    Some(match limit(&value, read)? {
        Limit::At((days, _)) => (Some(days.first), Some(days.end)),
        Limit::Between(Some((mut from, start)), Some((mut to, end))) => {
            if let Some(again) = to.again {
                // The first ones that end after this day, which can have begun before.
                let next = |day: Day| {
                    let mut all = [0, again].into_iter();
                    all.find_map(|after| days(end, day.plus(after)).filter(|days| days.end > day))
                };
                // In `上周到周三` there is such a day in the first part itself, and `月初到周五`
                // is not a few days. The last one is meant, unless less than the first part would
                // be left. `上周一到周三` is about one week.
                let is_next = match again {
                    7 => from.of_week,
                    _ => from.end < from.first.plus(again),
                };
                let is_now = from.first <= today && today < from.end;
                let least = if is_now {
                    from.first
                } else {
                    from.end.plus(-1)
                };
                if is_next {
                    to = next(from.first)?;
                } else if to.end <= least {
                    // There may be no other 29 February soon.
                    to = next(least).or((to.end > from.first).then_some(to))?;
                }
            } else if to.end <= from.first {
                match from.again {
                    Some(_) => from = days(start, to.end.plus(-1))?,
                    None => (from, to) = (to, from),
                }
            }
            (Some(from.first), Some(to.end))
        }
        Limit::Between(from, to) => (
            from.map(|(days, _)| days.first),
            to.map(|(days, _)| days.end),
        ),
        Limit::From((days, _)) => (Some(days.first), None),
        Limit::After((days, _)) => (Some(days.end), None),
        Limit::UpTo((days, _)) => (None, Some(days.end)),
        Limit::Before((days, _)) => (None, Some(days.first)),
    })
}

const NUMBERS: [&str; 12] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];

fn belongs_to_count(word: &str) -> bool {
    let unit = word.strip_suffix('s').unwrap_or(word);
    ["day", "week", "month", "year"].contains(&unit)
}

/// `三月`, `十五天` and `two weeks` with digits.
fn with_digits(value: &str) -> String {
    let mut words: Vec<&str> = value.split_whitespace().collect();
    for at in 1..words.len() {
        let mut units = ["day", "week", "month", "year"].iter();
        if units.any(|unit| words[at].starts_with(unit)) {
            let number = match words[at - 1] {
                "a" | "an" => Some(0),
                word => NUMBERS.iter().position(|number| *number == word),
            };
            let digits = "1 2 3 4 5 6 7 8 9 10 11 12";
            words[at - 1] = number
                .and_then(|number| digits.split(' ').nth(number))
                .unwrap_or(words[at - 1]);
        }
    }
    let value = words.join(" ");
    let is_number = |c: char| "一二两三四五六七八九十".contains(c);
    let mut result = String::new();
    let mut rest = &*value;
    while let Some(start) = rest.find(is_number) {
        let (before, number) = rest.split_at(start);
        result += before;
        let end = number.find(|c| !is_number(c)).unwrap_or(number.len());
        let (number, after) = number.split_at(end);
        // Not in `周一`.
        let counts = after.starts_with(|c| "年月日号天周个星至到-－~～".contains(c))
            && !result.ends_with(['周', '期', '拜']);
        match chinese_number(number).filter(|_| counts) {
            Some(number) => result += &number.to_string(),
            None => result += number,
        }
        rest = after;
    }
    result + rest
}

/// Up to 99.
fn chinese_number(text: &str) -> Option<usize> {
    let digit = |text: &str| {
        let text = if text == "两" { "二" } else { text };
        let mut digits = "一二三四五六七八九".chars();
        digits.position(|c| text.chars().eq([c])).map(|at| at + 1)
    };
    match text.split_once('十') {
        None => digit(text),
        Some((tens, ones)) => {
            let tens = if tens.is_empty() { 1 } else { digit(tens)? };
            let ones = if ones.is_empty() { 0 } else { digit(ones)? };
            Some(tens * 10 + ones)
        }
    }
}

/// `1-3月`, `12月1日至5日` and `Dec 25-31` with the unit, and with what stands before, at both
/// ends.
fn with_units(value: &str, today: Day) -> Option<String> {
    /// A month or day at the end, and what stands before it.
    fn last_number(text: &str) -> Option<(&str, u32)> {
        let before = text.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &text[before.len()..];
        let number = digits.parse().ok().filter(|_| digits.len() <= 2)?;
        Some((before, number))
    }
    let joined = value
        .replace(" - ", "-")
        .replace(" to ", "-")
        .replace(" and ", "-");
    let words = joined.split([' ', ',']).filter(|word| !word.is_empty());
    let mut words: Vec<&str> = words.collect();
    let months = words.iter().filter(|word| month_number(word).is_some());
    let days = words.iter().enumerate().find_map(|(at, word)| {
        let (from, to) = word.split_once(['-', '－', '~', '～'])?;
        let is_range = match (last_number(from)?, last_number(to)?) {
            (("", from), ("", to)) => from <= to,
            _ => false,
        };
        // In `Oct 1 to 3 days ago` it is no day of the month.
        let is_count = words.get(at + 1).is_some_and(|word| belongs_to_count(word));
        (is_range && !is_count).then_some((at, from, to))
    });
    if let Some((at, from, to)) = days.filter(|_| months.count() == 1) {
        words[at] = from;
        let from = words.join(" ");
        words[at] = to;
        return Some(format!("{from}..{}", words.join(" ")));
    }
    let value: String = value.split_whitespace().collect();
    let unit = value.chars().last().filter(|c| "月日号".contains(*c))?;
    let (rest, to) = last_number(value.strip_suffix(unit)?)?;
    let mut signs = ["..", "-", "－", "~", "～", "至", "到"].iter();
    let rest = signs.find_map(|sign| rest.strip_suffix(sign))?;
    let (before, from) = last_number(rest.strip_suffix(unit).unwrap_or(rest))?;
    if unit != '月' && from > to {
        return None;
    }
    let before = match (before, unit) {
        ("", '月') => String::new(),
        // The last time that there was such a day.
        ("", _) => {
            let months = i32::from(from > today.day);
            let (year, month) = months_ago(today, months);
            format!("{year}年{month}月")
        }
        (before, '月') if before.ends_with('年') => before.to_owned(),
        (before, '日' | '号') if before.ends_with('月') => before.to_owned(),
        _ => return None,
    };
    // The end of `2025年11-2月` is in the next year.
    let again = if from <= to { &*before } else { "" };
    Some(format!("{before}{from}{unit}..{again}{to}{unit}"))
}

/// Year and month.
fn months_ago(today: Day, months: i32) -> (i32, u32) {
    let month = today.year * 12 + today.month as i32 - 1 - months;
    (month.div_euclid(12), month.rem_euclid(12) as u32 + 1)
}

/// The number and the unit in `7days` and `2周`.
fn count(text: &str) -> Option<(i32, &str)> {
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &text[..text.len() - unit.len()];
    let number = digits.parse().ok().filter(|_| digits.len() <= 4)?;
    (number > 0).then_some((number, unit))
}

const RECENT: [&str; 7] = ["last", "past", "previous", "within", "最近", "过去", "近"];

/// The number of days in `last7days` and `最近2周`, and in `2周` when that was `2周内`.
fn recent_days(name: &str, within: bool) -> Option<i64> {
    let rest = RECENT.iter().find_map(|word| name.strip_prefix(word));
    let rest = rest.or(within.then_some(name))?;
    if rest == "半年" {
        return Some(183);
    }
    let (number, unit) = count(rest)?;
    let number = i64::from(number);
    Some(match unit {
        "day" | "days" | "天" | "日" => number,
        "week" | "weeks" | "周" | "星期" | "个星期" => number * 7,
        // From the same day some months ago, which is one day more.
        "month" | "months" | "月" | "个月" => number * 30 + 1,
        "year" | "years" | "年" => number * 365 + 1,
        _ => return None,
    })
}

/// The place of a month or a day of the week, which can be cut short as in `Dec`.
fn place(names: &str, name: &str) -> Option<usize> {
    let is_name = name.len() >= 3 && name.is_ascii();
    names
        .split(' ')
        .position(|full| is_name && full.starts_with(name))
}

/// 1 for `Jan`.
fn month_number(name: &str) -> Option<usize> {
    const NAMES: &str = "january february march april may june july august september october \
                         november december";
    place(NAMES, name).map(|at| at + 1)
}

/// 0 for `周一` and `Monday`.
fn weekday(name: &str) -> Option<i64> {
    const NAMES: &str = "monday tuesday wednesday thursday friday saturday sunday";
    let chinese = || {
        let weeks = ["周", "星期", "礼拜"];
        let day = weeks.iter().find_map(|week| name.strip_prefix(week))?;
        let at = "一二三四五六日天"
            .chars()
            .position(|c| day.chars().eq([c]))?;
        Some(at.min(6))
    };
    place(NAMES, name).or_else(chinese).map(|at| at as i64)
}

/// Whether a text can still become `last 7 days`, `this week` or `2 weeks ago`.
fn begins_recent_days(text: &str) -> bool {
    const UNITS: &str = "daysago dayago weeksago weekago monthsago monthago yearsago yearago \
                         个月前 个星期前";
    let name: String = text.to_lowercase().split_whitespace().collect();
    let digits = |text: &str| {
        let unit = text.trim_start_matches(|c: char| c.is_ascii_digit());
        (unit.len() < text.len()).then(|| unit.to_owned())
    };
    let mut words = RECENT.iter().chain(&NUMBERS).chain(&["this", "next", "a"]);
    let rest = words.find_map(|word| name.strip_prefix(word));
    let unit = match rest {
        Some(rest) => digits(rest).unwrap_or(rest.to_owned()),
        None => match digits(&name) {
            Some(unit) => unit,
            None => return false,
        },
    };
    UNITS.split(' ').any(|name| name.starts_with(&unit))
}

#[derive(Clone, Copy)]
struct Days {
    first: Day,
    /// The day after the last one.
    end: Day,
    /// For `周五` and `12-25`, which are the last ones: after how many days there are others.
    again: Option<i64>,
    /// A day of the week, such as `周五` or `上周五`.
    of_week: bool,
}

/// The days that a text such as `2026-12`, `2026年12月`, `12/29` or `last week` means.
fn days(text: &str, today: Day) -> Option<Days> {
    let span = |first: Day, end: Day| {
        Some(Days {
            first,
            end,
            again: None,
            of_week: false,
        })
    };
    let year = |year: i32| span(Day::new(year, 1, 1)?, Day::new(year + 1, 1, 1)?);
    let month = |year: i32, month: u32| {
        let next = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
        span(Day::new(year, month, 1)?, Day::new(next.0, next.1, 1)?)
    };
    let one = |day: Day| span(day, day.plus(1));
    let last = |days: Option<Days>, again: i64| {
        days.map(|days| Days {
            again: Some(again),
            ..days
        })
    };
    let of_week = |days: Option<Days>| {
        days.map(|days| Days {
            of_week: true,
            ..days
        })
    };
    // Up to today, which is one of them.
    let recent = |days: i64| {
        let start = today.plus(1 - days);
        span(Day::new(start.year, start.month, start.day)?, today.plus(1))
    };
    let monday = today.plus(-today.weekday());
    let words = text.split(|c: char| c.is_whitespace() || c == ',');
    let mut words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let digit = |c: char| c.is_ascii_digit();
    let named_month = words.iter().position(|word| month_number(word).is_some());
    let name = if let Some(at) = named_month {
        // `Dec 29, 2026` and `29 Dec 2026` are `12-29-2026`.
        let number = month_number(words.remove(at))?.to_string();
        let end = if words.is_empty() { "月" } else { "" };
        words.insert(0, &number);
        words.join("-") + end
    } else {
        // `2026 12` is a year and a word.
        let mut pairs = words.windows(2);
        if pairs.any(|two| two[0].ends_with(digit) && two[1].starts_with(digit)) {
            return None;
        }
        words.concat()
    };
    match &*name {
        "today" | "now" | "今天" | "今日" | "今" | "现在" => return one(today),
        "yesterday" | "昨天" | "昨日" => return one(today.plus(-1)),
        "前天" => return one(today.plus(-2)),
        "thisweek" | "本周" | "这周" | "本星期" | "这个星期" => {
            return span(monday, monday.plus(7));
        }
        "lastweek" | "previousweek" | "上周" | "上星期" | "上个星期" => {
            return span(monday.plus(-7), monday);
        }
        "pastweek" => return recent(7),
        "thismonth" | "本月" | "这个月" => return month(today.year, today.month),
        "lastmonth" | "previousmonth" | "上月" | "上个月" => {
            let (year, number) = months_ago(today, 1);
            return month(year, number);
        }
        "pastmonth" => return recent(31),
        "thisyear" | "今年" | "本年" => return year(today.year),
        "lastyear" | "previousyear" | "去年" => return year(today.year - 1),
        "前年" => return year(today.year - 2),
        "pastyear" => return recent(366),
        "年初" | "今年初" | "今年年初" => return one(Day::new(today.year, 1, 1)?),
        "月初" | "本月初" => return one(Day::new(today.year, today.month, 1)?),
        "半年前" => {
            let (year, number) = months_ago(today, 6);
            return month(year, number);
        }
        _ => {}
    }
    let mut ago = ["ago", "前"].iter();
    if let Some((number, unit)) = ago.find_map(|end| name.strip_suffix(end)).and_then(count) {
        // `1 week ago` is last week. `3月前` rather means before March.
        return match unit {
            "day" | "days" | "天" => one(today.plus(-i64::from(number))),
            "week" | "weeks" | "周" | "星期" | "个星期" => {
                let start = monday.plus(-7 * i64::from(number));
                span(start, start.plus(7))
            }
            "month" | "months" | "个月" => {
                let (year, number) = months_ago(today, number);
                month(year, number)
            }
            "year" | "years" | "年" => year(today.year - number),
            _ => None,
        };
    }
    // `去年12月` and `本月5日`.
    let years = [("去年", 1), ("前年", 2), ("今年", 0), ("本年", 0)];
    let years = years.map(|(word, ago)| (word, '年', ago * 12));
    let months = [("上个月", 1), ("上月", 1), ("本月", 0), ("这个月", 0)];
    let months = months.map(|(word, ago)| (word, '月', ago));
    for (word, unit, ago) in years.into_iter().chain(months) {
        if let Some(rest) = name
            .strip_prefix(word)
            .filter(|rest| rest.starts_with(digit))
        {
            let (year, month) = months_ago(today, ago);
            return days(
                &match unit {
                    '年' => format!("{year}年{rest}"),
                    _ => format!("{year}年{month}月{rest}"),
                },
                today,
            );
        }
    }
    let within = ["以内", "之内", "内"]
        .iter()
        .find_map(|end| name.strip_suffix(end));
    if let Some(days) = recent_days(within.unwrap_or(&name), within.is_some()) {
        return recent(days);
    }
    if let Some(name) = within.filter(|name| !name.ends_with('内')) {
        return days(name, today);
    }
    let weeks = [
        ("上个", -7),
        ("上", -7),
        ("last", -7),
        ("这个", 0),
        ("这", 0),
        ("本", 0),
        ("this", 0),
    ];
    for (week, start) in weeks {
        if let Some(day) = name.strip_prefix(week).and_then(weekday) {
            return of_week(one(monday.plus(start + day)));
        }
    }
    if let Some(day) = weekday(&name) {
        // The last one, which can be today.
        let ago = (today.weekday() - day).rem_euclid(7);
        return of_week(last(one(today.plus(-ago)), 7));
    }
    let is_month = name.ends_with('月');
    let is_part = name.ends_with(['日', '号', '年']) && !name.contains('月');
    let all_digits = name.bytes().all(|b| b.is_ascii_digit());
    let name = match all_digits && name.len() == 8 {
        // `20261229`
        true => format!("{}-{}-{}", &name[..4], &name[4..6], &name[6..]),
        false => name
            .replace(['年', '月', '/', '.'], "-")
            .replace(['日', '号'], ""),
    };
    // Each number, and whether it is a year.
    let parts = name.trim_end_matches('-').split('-').take(4).map(|part| {
        let digits = (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        let number = part.parse::<u32>().ok().filter(|_| digits)?;
        Some((number, part.len() == 4))
    });
    // As in American English, unless there is no such month.
    let month_first = |one: u32, other: u32| if one > 12 { (other, one) } else { (one, other) };
    // The last time that there was such a day.
    let latest = |month: u32, day: u32| {
        let this_year = Day::new(today.year, month, day).filter(|day| *day <= today);
        this_year.or_else(|| Day::new(today.year - 1, month, day))
    };
    match parts.collect::<Option<Vec<_>>>()?[..] {
        // `28-3日`, `10-12年` and `2026-10-12月` are no days.
        [(_, false), (_, false)] if is_month || is_part => None,
        [_, _, _, ..] if is_month => None,
        [(first, true)] => year(first as i32),
        [(first, false)] if is_month => last(month(latest(first, 1)?.year, first), 365),
        [(first, true), (second, _)] | [(second, false), (first, true)] => {
            month(first as i32, second)
        }
        [(first, false), (second, false)] => {
            let (month, day) = month_first(first, second);
            last(one(latest(month, day)?), 365)
        }
        [(year, true), (month, _), (day, _)] => one(Day::new(year as i32, month, day)?),
        [(first, false), (second, false), (year, true)] => {
            let (month, day) = month_first(first, second);
            one(Day::new(year as i32, month, day)?)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Expression::{All, Any, Exact, Extension, In, Kinds, Not, Pattern, Tag, Words};
    use std::time::{Duration, Instant};

    /// A Wednesday.
    const TODAY: Day = Day {
        year: 2026,
        month: 12,
        day: 30,
    };

    fn read(text: &str) -> Expression {
        parse(text, TODAY).expression
    }

    fn words(text: &str) -> Expression {
        Words(text.into())
    }

    #[test]
    fn words_and_operators() {
        let exact = |text: &str| Exact(text.into());
        let not = |part| Not(Box::new(part));
        let ext = |text: &str| Extension(text.into());
        for (text, expected) in [
            ("", All(vec![])),
            ("  年度  报告 ", words("年度 报告")),
            ("\"年度 报告\"", exact("年度 报告")),
            ("“年度 报告”", exact("年度 报告")),
            // Not finished yet.
            ("\"年度", exact("年度")),
            ("\"", All(vec![])),
            (
                "报告 \"终稿\" v2",
                All(vec![words("报告"), exact("终稿"), words("v2")]),
            ),
            ("*.jpg", Pattern("*.jpg".into())),
            ("a b OR c", Any(vec![words("a b"), words("c")])),
            ("a OR", words("a")),
            ("OR a", words("a")),
            // In lower case these are words.
            ("black or white", words("black or white")),
            ("a AND b", words("a b")),
            (
                "报告 NOT 草稿",
                All(vec![words("报告"), not(exact("草稿"))]),
            ),
            ("NOT", All(vec![])),
            ("a NOT", words("a")),
            (
                "(a OR b) c",
                All(vec![Any(vec![words("a"), words("b")]), words("c")]),
            ),
            ("NOT (a OR b)", not(Any(vec![exact("a"), exact("b")]))),
            ("(a", words("a")),
            (") a )", words("a")),
            ("报告(1).docx", words("报告(1).docx")),
            ("ext:pdf", ext("pdf")),
            ("ext:.PDF 报告", All(vec![ext("PDF"), words("报告")])),
            ("ext:pdf;docx", Any(vec![ext("pdf"), ext("docx")])),
            ("ext:(pdf OR docx)", Any(vec![ext("pdf"), ext("docx")])),
            ("(ext:pdf)", ext("pdf")),
            ("扩展名：pdf", ext("pdf")),
            ("NOT ext:tmp", not(ext("tmp"))),
            ("ext:", All(vec![])),
            ("报告 ext:", words("报告")),
            (r"in:D:\项目", In(r"D:\项目".into())),
            (
                "in:\"D:\\My Files\" a",
                All(vec![In(r"D:\My Files".into()), words("a")]),
            ),
            (
                "in:\"C:\\Program Files (x86)\"",
                In(r"C:\Program Files (x86)".into()),
            ),
            ("tag:重要", Tag("重要".into())),
            ("tag:\"to do\"", Tag("to do".into())),
            ("name:报告", words("报告")),
            ("报告 in:", words("报告")),
            ("报告 tag:", words("报告")),
            ("tag:# a", words("a")),
            // Not a condition.
            ("foo:bar", words("foo:bar")),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
    }

    #[test]
    fn what_follows_the_name_of_a_condition_stays_excluded() {
        for name in ["标签", "日期", "类型", "大小", "位置"] {
            for (sign, colon) in [("-", ":"), ("-", "："), ("NOT ", ":"), ("NOT ", "：")] {
                let text = format!("报告 {sign}{name}{colon} 草稿");
                assert_eq!(parse(&text, TODAY), parse("报告 -草稿", TODAY), "{text}");
            }
        }
        for text in [
            "报告 -作者： 草稿",
            "报告 -目录： 草稿",
            "报告 -(标签： 草稿)",
        ] {
            assert_eq!(parse(text, TODAY), parse("报告 -草稿", TODAY), "{text}");
        }
        // Without the space it is excluded as a part of a name.
        for text in ["日期：待定", "标题：草稿"] {
            let quoted = format!("-\"{text}\"");
            assert_eq!(parse(&format!("-{text}"), TODAY), parse(&quoted, TODAY));
        }
        // Without the sign it can be a part of a name.
        assert_eq!(read("日期： 待定"), words("日期： 待定"));
        assert_eq!(read("-标签： \"草稿\""), Not(Box::new(Tag("草稿".into()))));
        for text in [
            "位置:\"项目\",\"图片\"",
            "标签:\"重要\",\"草稿\"",
            "类型:图片,",
        ] {
            assert_eq!(parse(text, TODAY).ignored, [""; 0], "{text}");
        }
        for text in [
            "-标签: 草稿",
            "NOT tag: 草稿",
            "-size: \"草稿\"",
            "-日期: 草稿",
        ] {
            assert_eq!(parse(text, TODAY), parse("-草稿", TODAY), "{text}");
        }
    }

    #[test]
    fn signs_exclude_and_bars_separate() {
        let not = |part| Not(Box::new(part));
        let exact = |text: &str| Exact(text.into());
        let ext = |text: &str| Extension(text.into());
        for (text, expected) in [
            ("报告 -年度", All(vec![words("报告"), not(exact("年度"))])),
            (
                "报告 !年度 a",
                All(vec![words("报告"), not(exact("年度")), words("a")]),
            ),
            ("！年度", not(exact("年度"))),
            ("-ext:tmp", not(ext("tmp"))),
            ("!\"a b\"", not(exact("a b"))),
            // In parentheses as well, only names that are written like this are left out.
            ("-(草稿)", not(exact("草稿"))),
            ("-(a b)", not(All(vec![exact("a"), exact("b")]))),
            (
                "-(草稿 OR 旧版)",
                not(Any(vec![exact("草稿"), exact("旧版")])),
            ),
            (
                "NOT ((草稿 OR (a b)) -旧版 ext:pdf)",
                not(All(vec![
                    Any(vec![exact("草稿"), All(vec![exact("a"), exact("b")])]),
                    not(exact("旧版")),
                    ext("pdf"),
                ])),
            ),
            ("-name:草稿", not(exact("草稿"))),
            ("-(a) b", All(vec![not(exact("a")), words("b")])),
            ("(-a b)", All(vec![not(exact("a")), words("b")])),
            ("-*.tmp", not(Pattern("*.tmp".into()))),
            ("NOT -a", words("a")),
            // Words.
            ("a-b", words("a-b")),
            ("2026-12", words("2026-12")),
            ("a - b", words("a - b")),
            ("a -- b!", words("a -- b!")),
            ("\"a\"-b", All(vec![exact("a"), words("-b")])),
            // Not finished yet.
            ("报告 -", words("报告")),
            ("报告 -\"", words("报告")),
            ("报告 -ext:", words("报告")),
            ("报告 -\"\" a", words("报告 a")),
            ("a|b", Any(vec![words("a"), words("b")])),
            ("a b ｜ c", Any(vec![words("a b"), words("c")])),
            ("a|-b", Any(vec![words("a"), not(exact("b"))])),
            ("ext:pdf|ext:docx", Any(vec![ext("pdf"), ext("docx")])),
            ("ext:(pdf|docx)", Any(vec![ext("pdf"), ext("docx")])),
            ("a|", words("a")),
            ("|| a", words("a")),
            ("\"a|b\"", exact("a|b")),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
        assert_eq!(read("- a"), words("- a"));
    }

    #[test]
    fn extensions_and_patterns() {
        let ext = |text: &str| Extension(text.into());
        let pattern = |text: &str| Pattern(text.into());
        let both = Any(vec![ext("pdf"), ext("docx")]);
        for (text, expected) in [
            ("ext:docx pdf", All(vec![ext("docx"), words("pdf")])),
            ("ext:pdf,docx", both.clone()),
            ("ext:pdf，docx", both.clone()),
            ("ext:pdf、docx", both.clone()),
            ("ext:pdf；docx", both.clone()),
            ("ext:\"pdf;docx\"", both.clone()),
            ("ext:*.pdf;*.docx", both.clone()),
            ("ext: pdf,docx", both),
            ("ext:tar.gz", pattern("*.tar.gz")),
            ("ext:.tar.", ext("tar")),
            ("ext:doc*", pattern("*.doc*")),
            ("*.jpg;*.png", Any(vec![pattern("*.jpg"), pattern("*.png")])),
            (
                "*.jpg；*.png a",
                All(vec![
                    Any(vec![pattern("*.jpg"), pattern("*.png")]),
                    words("a"),
                ]),
            ),
            // The second one is about to be typed.
            ("*.jpg;", pattern("*.jpg")),
            ("*.jpg;*.", pattern("*.jpg")),
            ("*", pattern("*")),
            ("*.*", pattern("*.*")),
            // A semicolon can be a part of a name.
            ("a;b*", pattern("a;b*")),
            ("name:*.jpg;*.png", read("*.jpg;*.png")),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
    }

    #[test]
    fn paths() {
        let within = |folders: &[&str], rest: Vec<Expression>| {
            let folders = folders.iter().map(|folder| In((*folder).into()));
            group(folders.chain(rest).collect())
        };
        let pattern = |text: &str| Pattern(text.into());
        let exact = |text: &str| Exact(text.into());
        for (text, folders, rest) in [
            (r"项目\预算", &["项目"][..], vec![words("预算")]),
            (r"项目\预算 2026", &["项目"], vec![words("预算 2026")]),
            (r"a\b\c", &["a", "b"], vec![words("c")]),
            (r"My Files\报告", &["My Files"], vec![words("报告")]),
            (r"项目\", &["项目"], vec![]),
            (r"**\*.rs", &[], vec![pattern("*.rs")]),
            (r"..\src\a", &["src"], vec![words("a")]),
            (r"项目\A/B测试", &["项目"], vec![words("A/B测试")]),
            (r"A/B\报告", &["A B"], vec![words("报告")]),
            (r"D:\工作\项目", &[r"D:\工作"], vec![words("项目")]),
            (r"D：\工作\项目", &[r"D:\工作"], vec![words("项目")]),
            ("d:/工作/a/b", &["d:/工作/a"], vec![words("b")]),
            (r"D:\工作\", &[r"D:\工作"], vec![]),
            (r"D:\", &[r"D:\"], vec![]),
            ("D:/", &["D:/"], vec![]),
            (r"D:\a", &[r"D:\"], vec![words("a")]),
            (
                r"D:\My Files\报告 终稿",
                &[r"D:\My Files"],
                vec![words("报告 终稿")],
            ),
            (
                r"C:\Program Files (x86)\App\a",
                &[r"C:\Program Files (x86)\App"],
                vec![words("a")],
            ),
            (
                r"D:\照片 (1) 副本\a (2)",
                &[r"D:\照片 (1) 副本"],
                vec![words("a"), words("2")],
            ),
            (r"D:\工作\*.docx", &[r"D:\工作"], vec![pattern("*.docx")]),
            (
                r"D:\工作\*.jpg;*.png",
                &[r"D:\工作"],
                vec![Any(vec![pattern("*.jpg"), pattern("*.png")])],
            ),
            (r"\\server\share\x", &[r"\\server\share"], vec![words("x")]),
            (
                r"\\server\My Share\a\x y",
                &[r"\\server\My Share\a"],
                vec![words("x y")],
            ),
            (r"\\server\share\", &[r"\\server\share"], vec![]),
            (
                "//server/share/a/x",
                &["//server/share/a"],
                vec![words("x")],
            ),
            (
                "C:/Program Files (x86)/App/a",
                &["C:/Program Files (x86)/App"],
                vec![words("a")],
            ),
            (
                "\"D:\\My Files\\报告.docx\"",
                &[r"D:\My Files"],
                vec![exact("报告.docx")],
            ),
            (
                "\"D:\\My Files\\*.docx\"",
                &[r"D:\My Files"],
                vec![pattern("*.docx")],
            ),
            ("“项目\\预算”", &["项目"], vec![exact("预算")]),
            (r"in:项目\2026", &["项目", "2026"], vec![]),
            (r"in:项目\", &["项目"], vec![]),
            ("in:项目/2026", &["项目", "2026"], vec![]),
            (r"in: D:\工作", &[r"D:\工作"], vec![]),
            (r"in:D：\工作", &[r"D:\工作"], vec![]),
        ] {
            assert_eq!(read(text), within(folders, rest), "{text}");
        }
        let not = |part| Not(Box::new(part));
        for (text, expected) in [
            (
                r"报告 D:\工作\项目 ext:pdf",
                All(vec![
                    words("报告"),
                    In(r"D:\工作".into()),
                    words("项目"),
                    Extension("pdf".into()),
                ]),
            ),
            (
                r"a -D:\My Files\b c",
                All(vec![
                    words("a"),
                    not(All(vec![In(r"D:\My Files".into()), exact("b")])),
                    words("c"),
                ]),
            ),
            (r"a -b\", All(vec![words("a"), not(In("b".into()))])),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
        for text in [
            "http://example.com/a",
            "https:/",
            "a http://example.com/a b",
            "2026/12/29",
            "12/29/2026 报告",
            "报告 2026/",
            // Only `\` separates folders here.
            "TCP/IP 协议",
            "项目/预算 2026",
            "and/or",
            "1/2",
            "b/",
            "//server",
            "a / b",
            "/",
            r"\项目",
            // It is not known yet whether the name of the share goes on.
            r"\\server\share",
            r"D:",
        ] {
            assert_eq!(read(text), words(text), "{text}");
        }
    }

    /// Chinese names contain `？` and `＊` where Windows does not allow `?` and `*`.
    #[test]
    fn signs_of_full_width_are_no_wildcards() {
        for text in ["学习？", "＊", "？.txt", "重点＊ 为什么？"] {
            assert_eq!(read(text), words(text), "{text}");
        }
        assert_eq!(read("-学习？"), Not(Box::new(Exact("学习？".into()))));
        assert_eq!(read(r"为什么？\a"), read(r"in:为什么？ a"));
    }

    #[test]
    fn conditions_have_other_names() {
        for (texts, usual) in [
            (
                &[
                    "修改:今天",
                    "modified:today",
                    "datemodified:today",
                    "修改日期：今天",
                    "修改时间:今天",
                ][..],
                "date:today",
            ),
            (
                &[
                    "后缀:pdf",
                    "后缀名：pdf",
                    "suffix:pdf",
                    "fileextension:pdf",
                    "文件扩展名:pdf",
                ],
                "ext:pdf",
            ),
            (
                &[
                    "目录:项目",
                    "location:项目",
                    "path:项目",
                    "路径:项目",
                    "folder:项目",
                    "文件夹:项目",
                    "directory:项目",
                    "under:项目",
                    "folderpath:项目",
                    "文件夹路径:项目",
                    "所在位置:项目",
                    "所在文件夹:项目",
                ],
                "in:项目",
            ),
            (&["filename:a", "文件名:a", "名称：a"], "name:a"),
            (
                &[
                    "filetype:图片",
                    "itemtype:图片",
                    "文件类型：图片",
                    "格式:图片",
                ],
                "type:图片",
            ),
            (&["filesize:>1MB", "文件大小:>1MB"], "size:>1MB"),
            (&["tags:重要", "标记:重要"], "tag:重要"),
        ] {
            for text in texts {
                assert_eq!(read(text), read(usual), "{text}");
                assert_eq!(parse(text, TODAY).ignored, [""; 0], "{text}");
            }
        }
        // Not conditions. A name can contain the colon of a Chinese keyboard.
        for text in [
            "http://example.com",
            "file:///a",
            "foo:bar",
            "10:30",
            "会议：纪要",
            "标题：年度报告",
            "作者：张三",
        ] {
            assert_eq!(read(text), words(text), "{text}");
        }
    }

    #[test]
    fn usual_names_are_no_conditions() {
        for text in [
            "报告 - 副本.docx",
            "第1-3章",
            "周报(1-5)",
            "2026~2027计划",
            "1-3月数据",
            "Smith, John",
            "Meeting - Dec 2026",
            "to do list",
            "size chart",
            "视频会议",
            "C#",
            "~$报告",
            ".gitignore",
        ] {
            assert_eq!(parse(text, TODAY).expression, words(text), "{text}");
        }
    }

    /// The colon of full width can be a part of a name, and `:` cannot.
    #[test]
    fn a_colon_of_full_width_can_belong_to_a_name() {
        for text in [
            "修改：第三稿.docx",
            "修改：今天",
            "格式：说明",
            "格式：pdf",
            "目录：第一章",
            "路径：项目",
            "创建：2026",
            "日期：待定.txt",
            "日期：2026-12-30.docx",
            "日期：（待定）.txt",
            "日期： 待定",
            "日期：Dezember 2026 a",
            "类型：待定",
            "类型：图片、某种",
            "类型：A.docx",
            "扩展名：说明",
            "扩展名：说明.docx",
            "大小：A4.docx",
            "创建日期：待定",
            "标签： 重要",
            "会议 标题：年度报告",
        ] {
            let found = parse(text, TODAY);
            assert_eq!(found.expression, words(text), "{text}");
            assert_eq!(found.ignored, [""; 0], "{text}");
        }
        assert_eq!(
            read("日期：“某天”"),
            All(vec![words("日期："), Exact("某天".into())])
        );
        // Only the caller knows whether there is such a folder or tag.
        let or_words = |condition: Expression, text: &str| {
            Expression::Listed(Box::new(condition), Box::new(words(text)))
        };
        for (text, expected) in [
            (
                "位置：北京.docx",
                or_words(In("北京.docx".into()), "位置：北京.docx"),
            ),
            (
                "标签：重点.txt",
                or_words(Tag("重点.txt".into()), "标签：重点.txt"),
            ),
            (
                "-标签：重点",
                Not(Box::new(Expression::Listed(
                    Box::new(Tag("重点".into())),
                    Box::new(Exact("标签：重点".into())),
                ))),
            ),
            (
                "标签：重要、待审核 a",
                All(vec![
                    or_words(read("标签:重要、待审核"), "标签：重要、待审核"),
                    words("a"),
                ]),
            ),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
        // Certainly conditions.
        for (text, usual) in [
            ("日期：今天", "date:today"),
            ("类型：图片", "kind:图片"),
            ("扩展名：pdf，docx", "ext:pdf,docx"),
            ("扩展名：tar.gz", "ext:tar.gz"),
            ("扩展名：doc*", "ext:doc*"),
            ("大小：>1MB", "size:>1MB"),
            ("名称：报告*", "name:报告*"),
            (r"位置：D:\工作", r"in:D:\工作"),
            (r"位置：项目\2026", r"in:项目\2026"),
            ("标签：\"重要\"", "tag:\"重要\""),
            ("标签：重要|待审核", "tag:重要|待审核"),
            ("日期：", ""),
            ("标签：", ""),
        ] {
            assert_eq!(read(text), read(usual), "{text}");
        }
    }

    /// The index does not have what these conditions of Windows ask for.
    #[test]
    fn conditions_that_cannot_be_checked_are_listed() {
        for (text, rest, ignored) in [
            ("created:today 报告", "报告", "created:today"),
            ("创建日期：2026-12 报告", "报告", "创建日期：2026-12"),
            ("创建时间:last week 报告", "报告", "创建时间:last week"),
            ("datecreated:>2026 报告", "报告", "datecreated:>2026"),
            ("创建日期: 2026-12 报告", "报告", "创建日期: 2026-12"),
            ("创建日期:待定 报告", "报告", "创建日期:待定"),
            ("accessed:昨天 报告", "报告", "accessed:昨天"),
            ("拍摄日期:2026 报告", "报告", "拍摄日期:2026"),
            ("作者:张三 报告", "报告", "作者:张三"),
            ("content:\"a b\" 报告", "报告", "content:\"a b\""),
        ] {
            let found = parse(text, TODAY);
            assert_eq!(found.expression, words(rest), "{text}");
            assert_eq!(found.ignored, [ignored], "{text}");
        }
        for text in ["created:", "创建日期：", "作者:", "created:>"] {
            assert_eq!(parse(text, TODAY).ignored, [""; 0], "{text}");
        }
    }

    #[test]
    fn a_bar_can_stand_between_values() {
        for (text, same) in [
            ("kind:图片|视频", "kind:图片,视频"),
            ("kind:图片｜视频 a", "kind:图片,视频 a"),
            ("类型:图片|pdf|文件夹", "类型:图片,pdf,文件夹"),
            ("ext:pdf|docx", "ext:pdf,docx"),
            ("date:today|last week", "date:today OR date:last week"),
            ("size:>1GB|<1KB a", "(size:>1GB OR size:<1KB) a"),
            (r"in:D:\a|D:\b", r"in:D:\a OR in:D:\b"),
            // Not values.
            ("kind:图片|报告", "kind:图片 OR 报告"),
            ("ext:pdf|报告", "ext:pdf OR 报告"),
            ("kind:图片|ext:pdf", "kind:图片 OR ext:pdf"),
            ("kind:图片|", "kind:图片"),
            ("kind:图片||视频", "kind:图片 OR 视频"),
            ("标签:重要|待审核 a", "标签:(重要 OR 待审核) a"),
            ("标签:重要|\"to do\"", "标签:重要 OR 标签:\"to do\""),
            ("位置:项目|图片", "位置:(项目 OR 图片)"),
            ("标签:重要|ext:pdf", "标签:重要 OR ext:pdf"),
            ("标签:重要|-草稿", "标签:重要 OR -草稿"),
            ("标签:重要|(a b)", "标签:重要 OR (a b)"),
            ("位置:项目|*.jpg", "位置:项目 OR *.jpg"),
            ("标签:重要 | 待审核", "标签:重要 OR 待审核"),
        ] {
            assert_eq!(read(text), read(same), "{text}");
        }
    }

    #[test]
    fn quotes_and_minus_signs_of_chinese_keyboards() {
        let exact = |text: &str| Exact(text.into());
        for (text, expected) in [
            ("－草稿", Not(Box::new(exact("草稿")))),
            ("报告 －ext:tmp", read("报告 -ext:tmp")),
            ("a－b", words("a－b")),
            ("a － b", words("a － b")),
            ("「年度 报告」", exact("年度 报告")),
            ("「年度", exact("年度")),
            ("「a “b” c」 d", All(vec![exact("a “b” c"), words("d")])),
            ("“a 「b」 c”", exact("a 「b」 c")),
            ("标签:「to do」", Tag("to do".into())),
            ("ext:「pdf；docx」", read("ext:pdf,docx")),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
    }

    #[test]
    fn kinds_and_types() {
        use FileKind as Kind;
        for (texts, expected) in [
            (
                &[
                    "kind:pic",
                    "kind:picture",
                    "种类：图片",
                    "KIND:Photos",
                    "kind:=picture",
                    "类型:图片",
                    "类型: 图片",
                    "类型:图片文件",
                    "type:image",
                ][..],
                &[Kind::Image][..],
            ),
            (&["类型:文件夹", "type:folder"], &[Kind::Folder]),
            (
                &["类型:PPT", "kind:演示", "kind:幻灯片"],
                &[Kind::Presentation],
            ),
            (&["类型:word", "kind:Word"], &[Kind::Document]),
            (&["类型:excel", "kind:表格"], &[Kind::Spreadsheet]),
            (&["类型:exe", "kind:软件"], &[Kind::Application]),
            (
                &["类型:音视频", "kind:媒体", "kind:media"],
                &[Kind::Video, Kind::Audio],
            ),
            (
                &["kind:压缩包", "kind:压缩文件", "类型:zip"],
                &[Kind::Archive],
            ),
            (&["kind:代码", "kind:code"], &[Kind::Code]),
            (&["kind:其他", "类型：其它"], &[Kind::Other]),
            (
                &["kind:=document", "kind:documents", "类型:文档"],
                &[
                    Kind::Document,
                    Kind::Spreadsheet,
                    Kind::Presentation,
                    Kind::Pdf,
                    Kind::Text,
                ],
            ),
        ] {
            for text in texts {
                assert_eq!(read(text), Kinds(expected.to_vec()), "{text}");
            }
        }
        let files = read("类型:文件");
        assert!(matches!(files, Kinds(kinds) if kinds.len() == 15));
        for (text, extension) in [
            ("类型:pdf", "pdf"),
            ("type: .pdf", "pdf"),
            ("type:.doc", "doc"),
            ("type:gf1", "gf1"),
            ("kind:docx", "docx"),
            ("kind:.gf1", "gf1"),
        ] {
            assert_eq!(read(text), Extension(extension.into()), "{text}");
        }
    }

    #[test]
    fn conditions_that_are_not_understood_are_listed() {
        for (text, expression, ignored) in [
            ("date:soon", All(vec![]), &["date:soon"][..]),
            ("报告 kind:pictur a", words("报告 a"), &["kind:pictur"]),
            ("(size:10X a) b", words("a b"), &["size:10X"]),
            (
                "-类型:待定 日期:\"某天\" OR ext:pdf",
                Extension("pdf".into()),
                &["类型:待定", "日期:\"某天\""],
            ),
            (
                "kind:图片;某种 a",
                All(vec![Kinds(vec![FileKind::Image]), words("a")]),
                &["kind:图片;某种"],
            ),
            ("date:last 7 da", All(vec![]), &["date:last 7 da"]),
            ("date:last report", words("report"), &["date:last"]),
            // The numbers belong to it.
            (
                "date:Dezember 2026 报告",
                words("报告"),
                &["date:Dezember 2026"],
            ),
            ("date:before 202", All(vec![]), &["date:before 202"]),
            // Words after a space are only a value when they make sense as one.
            ("会议 日期: 待定", words("会议 待定"), &[]),
            ("会议 类型: 待定", words("会议 待定"), &[]),
            ("会议 位置: 北京", words("会议 北京"), &[]),
            ("会议 标签: 重要", words("会议 重要"), &[]),
            ("ext: 报告.docx", words("报告.docx"), &[]),
            ("date: \"某天\"", Exact("某天".into()), &[]),
        ] {
            let found = parse(text, TODAY);
            assert_eq!(found.expression, expression, "{text}");
            assert_eq!(found.ignored, ignored, "{text}");
        }
        for text in [
            "ext:",
            "ext:.",
            "ext:*.",
            "type:",
            "kind:",
            "kind:=",
            "size:",
            "size:>",
            "size: >",
            "size:..",
            "date:",
            "date:<=",
            "date: ",
            "in:",
            "in: ",
            "tag:",
            "tag:#",
            "name:",
            "ext:()",
            "date:\"\"",
            "报告",
        ] {
            assert_eq!(parse(text, TODAY).ignored, [""; 0], "{text}");
        }
    }

    #[test]
    fn typing_does_not_change_what_is_already_there() {
        let whole = "报告 date:last 7 da";
        for (end, _) in whole.char_indices().skip("报告 date:".chars().count()) {
            assert_eq!(read(&whole[..end]), words("报告"), "{}", &whole[..end]);
        }
        assert!(matches!(read("报告 date:last 7 day"), All(parts) if parts.len() == 2));
        for whole in [
            "报告 size:5MB or more",
            "报告 date:next week",
            "报告 date:two weeks ago",
        ] {
            for (end, _) in whole.char_indices().skip("报告 date:".chars().count()) {
                let found = format!("{:?}", read(&whole[..end]));
                assert_eq!(found.matches("Words").count(), 1, "{}", &whole[..end]);
                assert!(found.contains("Words(\"报告\")"), "{}", &whole[..end]);
            }
        }
        for text in [
            "date:Nov t",
            "date:Nov to",
            "date:between Jan a",
            "date:between Jan and",
            "size:1MB to",
        ] {
            let found = read(&format!("报告 {text}"));
            assert!(
                matches!(&found, All(parts) if parts.len() == 2 && parts.contains(&words("报告"))),
                "{text}: {found:?}"
            );
        }
        // Here nothing can follow.
        for text in ["日期:昨天 t", "date:Jan to Feb t", "date:2026-1..2026-2 to"] {
            let last = text.rsplit(' ').next().unwrap();
            let found = read(text);
            assert!(
                matches!(&found, All(parts) if parts.contains(&words(last))),
                "{text}: {found:?}"
            );
        }
        for whole in [
            "报告 size:less than",
            "报告 date:2 weeks ag",
            "报告 date:within 7 d",
        ] {
            for (end, _) in whole.char_indices().skip("报告 date:".chars().count()) {
                assert_eq!(read(&whole[..end]), words("报告"), "{}", &whole[..end]);
            }
        }
    }

    #[test]
    fn conditions_that_make_no_sense_yet_are_left_out() {
        for text in [
            "kind:",
            "kind:pictur",
            "size:",
            "size:>",
            "size:10X",
            "date:20x",
            "date:..",
        ] {
            assert_eq!(read(&format!("{text} a")), words("a"), "{text}");
        }
    }

    #[test]
    fn sizes() {
        const KB: u64 = 1024;
        const MB: u64 = 1024 * KB;
        const MOST: u64 = u64::MAX;
        for (text, least, most) in [
            ("size:100", 100, 100),
            ("size:>10MB", 10 * MB + 1, MOST),
            ("size:>=10MB", 10 * MB, MOST),
            ("size:<1KB", 0, KB - 1),
            ("size:<=1kb", 0, KB),
            ("大小：＞10MB", 10 * MB + 1, MOST),
            ("size:1MB..5MB", MB, 5 * MB),
            ("size:1.5MB..", 3 * MB / 2, MOST),
            ("size:..1MB", 0, MB),
            ("size:10KB", 9 * KB + 512, 10 * KB + 511),
            ("size:empty", 0, 0),
            ("size:large", 128 * MB + 1, 1024 * MB),
            ("size:大", 128 * MB + 1, 1024 * MB),
            ("size:>large", 1024 * MB + 1, MOST),
            ("size:<0", MOST, 0),
            ("size:99999999999999999999TB", MOST, MOST),
            ("size:>1 MB", MB + 1, MOST),
            ("size: >1MB", MB + 1, MOST),
            ("size:> 1 MB", MB + 1, MOST),
            ("size: > 1 MB", MB + 1, MOST),
            ("size:1 MB .. 5 MB", MB, 5 * MB),
            ("大小:>1兆", MB + 1, MOST),
            ("大小： <= 1 千字节", 0, KB),
            ("大小: 大", 128 * MB + 1, 1024 * MB),
            ("大小:1MB以上", MB, MOST),
            ("大小:1 MB 以上", MB, MOST),
            ("大小：1MB以下", 0, MB),
            ("大小:1MB以内", 0, MB),
            ("大小:大于1MB", MB + 1, MOST),
            ("大小: 大于 1 MB", MB + 1, MOST),
            ("大小:超过1MB", MB + 1, MOST),
            ("大小:小于1MB", 0, MB - 1),
            ("大小:至少1MB", MB, MOST),
            ("大小:不超过1MB", 0, MB),
            ("大小:1MB-5MB", MB, 5 * MB),
            ("size:1 MB - 5 MB", MB, 5 * MB),
            ("大小:1MB~5MB", MB, 5 * MB),
            ("大小:1MB～", MB, MOST),
            ("大小:1MB到5MB", MB, 5 * MB),
            ("大小:1-5MB", MB, 5 * MB),
            ("size:1..5mb", MB, 5 * MB),
            ("size:>1mib", MB + 1, MOST),
            ("大小:大于等于1MB", MB, MOST),
            ("大小:大于或等于1MB", MB, MOST),
            ("大小:小于等于1MB", 0, MB),
            ("size:5MB+", 5 * MB, MOST),
            ("size:less than 1MB", 0, MB - 1),
            ("size:More Than 1 MB", MB + 1, MOST),
            ("size:at least 1MB", MB, MOST),
            ("size:at most 1MB", 0, MB),
            ("大小:从1MB到5MB", MB, 5 * MB),
            // The other way round.
            ("大小:1GB-500MB", 500 * MB, 1024 * MB),
            ("size:5MB..1MB", MB, 5 * MB),
            ("size:5 MB or more", 5 * MB, MOST),
            ("size:5MB or larger", 5 * MB, MOST),
            ("size:5MB or less", 0, 5 * MB),
            ("size:5 MB or smaller", 0, 5 * MB),
            ("大小:等于5MB", 9 * MB / 2, 11 * MB / 2 - 1),
            ("size:no more than 5MB", 0, 5 * MB),
            ("size:no less than 5MB", 5 * MB, MOST),
            ("size:greater than or equal to 5MB", 5 * MB, MOST),
        ] {
            assert_eq!(read(text), Expression::Size(least, most), "{text}");
        }
        // The operator, and not a part of the value.
        assert_eq!(
            read("size:>1MB OR more"),
            Any(vec![Expression::Size(MB + 1, MOST), words("more")])
        );
        let small = Expression::Size(MB + 1, MOST);
        for (text, word) in [("size:>1 MB 报告", "报告"), ("size:>1MB 2", "2")] {
            assert_eq!(read(text), All(vec![small.clone(), words(word)]), "{text}");
        }
    }

    #[test]
    fn dates() {
        let day = |year, month, day| Some(Day { year, month, day });
        for (text, from, to) in [
            ("date:today", day(2026, 12, 30), day(2026, 12, 31)),
            ("date:昨天", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:this week", day(2026, 12, 28), day(2027, 1, 4)),
            ("日期：上周", day(2026, 12, 21), day(2026, 12, 28)),
            ("date:\"last month\"", day(2026, 11, 1), day(2026, 12, 1)),
            ("date:lastyear", day(2025, 1, 1), day(2026, 1, 1)),
            ("date:2026", day(2026, 1, 1), day(2027, 1, 1)),
            ("date:2026-12", day(2026, 12, 1), day(2027, 1, 1)),
            ("date:2026/2/28", day(2026, 2, 28), day(2026, 3, 1)),
            ("date:2026年3月", day(2026, 3, 1), day(2026, 4, 1)),
            ("date:2026年3月5日", day(2026, 3, 5), day(2026, 3, 6)),
            ("date:>2026-03", day(2026, 4, 1), None),
            ("date:>=2026-03-05", day(2026, 3, 5), None),
            ("date:<2026", None, day(2026, 1, 1)),
            ("date:<= 2026", None, day(2027, 1, 1)),
            ("date:2026-01..2026-03", day(2026, 1, 1), day(2026, 4, 1)),
            ("date:2026-01..", day(2026, 1, 1), None),
            ("日期: 今天", day(2026, 12, 30), day(2026, 12, 31)),
            ("日期:前天", day(2026, 12, 28), day(2026, 12, 29)),
            ("日期:最近7天", day(2026, 12, 24), day(2026, 12, 31)),
            ("日期:最近 7 天", day(2026, 12, 24), day(2026, 12, 31)),
            ("日期:过去 7 天", day(2026, 12, 24), day(2026, 12, 31)),
            ("日期:近两周", day(2026, 12, 17), day(2026, 12, 31)),
            ("日期:近30天", day(2026, 12, 1), day(2026, 12, 31)),
            ("日期:最近一个月", day(2026, 11, 30), day(2026, 12, 31)),
            ("date:last 7 days", day(2026, 12, 24), day(2026, 12, 31)),
            ("date:Past 30 Days", day(2026, 12, 1), day(2026, 12, 31)),
            ("date: last 1 day", day(2026, 12, 30), day(2026, 12, 31)),
            ("日期:本月", day(2026, 12, 1), day(2027, 1, 1)),
            ("日期:今年", day(2026, 1, 1), day(2027, 1, 1)),
            ("日期:去年", day(2025, 1, 1), day(2026, 1, 1)),
            ("date:20261229", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:12-29", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:12/29", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:12月29日", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:12/31", day(2025, 12, 31), day(2026, 1, 1)),
            ("date:29/12", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:12/29/2026", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:29/12/2026", day(2026, 12, 29), day(2026, 12, 30)),
            ("date:3/5/2026", day(2026, 3, 5), day(2026, 3, 6)),
            ("date:3月", day(2026, 3, 1), day(2026, 4, 1)),
            ("date:2026 年 3 月 5 日", day(2026, 3, 5), day(2026, 3, 6)),
            ("date:11-1..12-31", day(2026, 11, 1), day(2027, 1, 1)),
            ("date:12-20..1-5", day(2026, 12, 20), day(2027, 1, 6)),
            ("日期:2025年1月到3月", day(2025, 1, 1), day(2025, 4, 1)),
            (
                "日期:2026-12-01~2026-12-31",
                day(2026, 12, 1),
                day(2027, 1, 1),
            ),
            (
                "日期:2026-12-01 - 2026-12-31",
                day(2026, 12, 1),
                day(2027, 1, 1),
            ),
            (
                "日期:2026-12-01至2026-12-31",
                day(2026, 12, 1),
                day(2027, 1, 1),
            ),
            ("日期:2026/12/1～", day(2026, 12, 1), None),
            ("date:2025-2026", day(2025, 1, 1), day(2027, 1, 1)),
            ("date:2025 to 2026", day(2025, 1, 1), day(2027, 1, 1)),
            ("日期:7天内", day(2026, 12, 24), day(2026, 12, 31)),
            ("日期:7 天以内", day(2026, 12, 24), day(2026, 12, 31)),
            ("日期:最近三天内", day(2026, 12, 28), day(2026, 12, 31)),
            ("日期:半年内", day(2026, 7, 1), day(2026, 12, 31)),
            ("日期:最近半年", day(2026, 7, 1), day(2026, 12, 31)),
            ("日期:本周内", day(2026, 12, 28), day(2027, 1, 4)),
            ("日期:上周五", day(2026, 12, 25), day(2026, 12, 26)),
            ("日期:上个星期天", day(2026, 12, 27), day(2026, 12, 28)),
            ("日期:本周一", day(2026, 12, 28), day(2026, 12, 29)),
            // The last one, which can be today.
            ("日期:周三", day(2026, 12, 30), day(2026, 12, 31)),
            ("日期:星期四", day(2026, 12, 24), day(2026, 12, 25)),
            ("date:monday", day(2026, 12, 28), day(2026, 12, 29)),
            ("date:last friday", day(2026, 12, 25), day(2026, 12, 26)),
            ("date:Fri", day(2026, 12, 25), day(2026, 12, 26)),
            ("date:Dec 2026", day(2026, 12, 1), day(2027, 1, 1)),
            ("date:december", day(2026, 12, 1), day(2027, 1, 1)),
            ("date:5 May 2026", day(2026, 5, 5), day(2026, 5, 6)),
            ("date:Sept 12, 2026", day(2026, 9, 12), day(2026, 9, 13)),
            ("date:before 2026", None, day(2026, 1, 1)),
            ("date:after 2025", day(2026, 1, 1), None),
            ("date:since Dec 2026", day(2026, 12, 1), None),
            ("日期:2026年以前", None, day(2026, 1, 1)),
            ("日期:2026年以来", day(2026, 1, 1), None),
            ("日期:2026年3月以后", day(2026, 3, 1), None),
            ("日期:2026年起", day(2026, 1, 1), None),
            ("日期:12月1日前", None, day(2026, 12, 1)),
            ("日期:2026年前", None, day(2026, 1, 1)),
            ("日期:1-3月", day(2026, 1, 1), day(2026, 4, 1)),
            ("日期:3-5月", day(2026, 3, 1), day(2026, 6, 1)),
            ("日期:3月份", day(2026, 3, 1), day(2026, 4, 1)),
            ("日期:3至5月份", day(2026, 3, 1), day(2026, 6, 1)),
            ("日期:10-12月", day(2026, 10, 1), day(2027, 1, 1)),
            ("日期:10 - 12 月", day(2026, 10, 1), day(2027, 1, 1)),
            ("日期:11-2月", day(2026, 11, 1), day(2027, 3, 1)),
            ("日期:2025年10-12月", day(2025, 10, 1), day(2026, 1, 1)),
            ("日期:去年10~12月", day(2025, 10, 1), day(2026, 1, 1)),
            ("日期:3-5日", day(2026, 12, 3), day(2026, 12, 6)),
            ("日期:12月1-5日", day(2026, 12, 1), day(2026, 12, 6)),
            ("日期:2025年12月1至5日", day(2025, 12, 1), day(2025, 12, 6)),
            ("日期:12月1日至5日", day(2026, 12, 1), day(2026, 12, 6)),
            ("日期:2025年3月-5月", day(2025, 3, 1), day(2025, 6, 1)),
            ("日期:2025年11-2月", day(2025, 11, 1), day(2026, 3, 1)),
            ("日期:上个月1-5号", day(2026, 11, 1), day(2026, 11, 6)),
            ("日期:2026-12-01至今", day(2026, 12, 1), day(2026, 12, 31)),
            ("日期:2026年12月到现在", day(2026, 12, 1), day(2026, 12, 31)),
            ("日期:去年12月", day(2025, 12, 1), day(2026, 1, 1)),
            ("日期:今年3月", day(2026, 3, 1), day(2026, 4, 1)),
            ("日期:去年12月25日", day(2025, 12, 25), day(2025, 12, 26)),
            ("日期:三天前", day(2026, 12, 27), day(2026, 12, 28)),
            ("日期:3 天前", day(2026, 12, 27), day(2026, 12, 28)),
            // Like last week, last month and last year.
            ("date:2 weeks ago", day(2026, 12, 14), day(2026, 12, 21)),
            ("date:1 week ago", day(2026, 12, 21), day(2026, 12, 28)),
            ("日期:两个月前", day(2026, 10, 1), day(2026, 11, 1)),
            ("日期:12个月前", day(2025, 12, 1), day(2026, 1, 1)),
            ("日期:一年前", day(2025, 1, 1), day(2026, 1, 1)),
            ("date:from 2025 to 2026", day(2025, 1, 1), day(2027, 1, 1)),
            (
                "date:between 2025 and 2026",
                day(2025, 1, 1),
                day(2027, 1, 1),
            ),
            ("date:from 2025", day(2025, 1, 1), None),
            ("日期:从2025年到2026年", day(2025, 1, 1), day(2027, 1, 1)),
            ("日期:自2026年以来", day(2026, 1, 1), None),
            ("date:within 7 days", day(2026, 12, 24), day(2026, 12, 31)),
            // The next such day after the start.
            ("日期:周一到周五", day(2026, 12, 28), day(2027, 1, 2)),
            ("日期:本周一至周五", day(2026, 12, 28), day(2027, 1, 2)),
            ("日期:上周一到周五", day(2026, 12, 21), day(2026, 12, 26)),
            ("date:monday to friday", day(2026, 12, 28), day(2027, 1, 2)),
            ("日期:周日到周六", day(2026, 12, 27), day(2027, 1, 3)),
            ("date:Dec 25 - Dec 31", day(2026, 12, 25), day(2027, 1, 1)),
            ("date:Nov 15 - Jan 10", day(2026, 11, 15), day(2027, 1, 11)),
            ("date:Nov to Feb", day(2026, 11, 1), day(2027, 3, 1)),
            ("date:Dec to Jan", day(2026, 12, 1), day(2027, 2, 1)),
            ("date:Nov 15 - Nov", day(2026, 11, 15), day(2026, 12, 1)),
            ("日期:12-31..12-1", day(2025, 12, 31), day(2026, 12, 2)),
            // The last such day before the end.
            ("日期:周三到昨天", day(2026, 12, 23), day(2026, 12, 30)),
            ("日期:11月到2026-10-31", day(2025, 11, 1), day(2026, 11, 1)),
            ("date:Dec 25-31", day(2026, 12, 25), day(2027, 1, 1)),
            ("date:Oct 12 - 15", day(2026, 10, 12), day(2026, 10, 16)),
            ("date:12-15 Oct 2025", day(2025, 10, 12), day(2025, 10, 16)),
            ("日期:三月", day(2026, 3, 1), day(2026, 4, 1)),
            ("日期:十二月", day(2026, 12, 1), day(2027, 1, 1)),
            ("日期:今年三月", day(2026, 3, 1), day(2026, 4, 1)),
            (
                "日期:去年十月二十一日",
                day(2025, 10, 21),
                day(2025, 10, 22),
            ),
            ("日期:三到五月", day(2026, 3, 1), day(2026, 6, 1)),
            ("日期:十五天内", day(2026, 12, 16), day(2026, 12, 31)),
            ("日期:3月后", day(2026, 3, 1), None),
            ("日期:3月5日后", day(2026, 3, 5), None),
            ("日期:三天以前", None, day(2026, 12, 27)),
            ("日期:20年以前", None, day(2006, 1, 1)),
            ("日期:半年前", day(2026, 6, 1), day(2026, 7, 1)),
            ("日期:年初至今", day(2026, 1, 1), day(2026, 12, 31)),
            ("日期:月初至今", day(2026, 12, 1), day(2026, 12, 31)),
            ("日期:截至昨天", None, day(2026, 12, 30)),
            ("日期:截止到昨天", None, day(2026, 12, 30)),
            ("date:two weeks ago", day(2026, 12, 14), day(2026, 12, 21)),
            ("date:a year ago", day(2025, 1, 1), day(2026, 1, 1)),
            ("date:last two weeks", day(2026, 12, 17), day(2026, 12, 31)),
            ("date:in 2025", day(2025, 1, 1), day(2026, 1, 1)),
            ("date:2025 or later", day(2025, 1, 1), None),
            ("date:2025 or earlier", None, day(2026, 1, 1)),
            // The end is not in the first part itself.
            ("日期:上周到周三", day(2026, 12, 21), day(2026, 12, 31)),
            ("日期:上周到周一", day(2026, 12, 21), day(2026, 12, 29)),
            ("日期:上周到周日", day(2026, 12, 21), day(2026, 12, 28)),
            ("日期:本周到周一", day(2026, 12, 28), day(2026, 12, 29)),
            ("日期:本月到周五", day(2026, 12, 1), day(2026, 12, 26)),
            ("日期:12月到周五", day(2026, 12, 1), day(2026, 12, 26)),
            ("日期:去年到周五", day(2025, 1, 1), day(2026, 12, 26)),
            ("日期:去年到3月", day(2025, 1, 1), day(2026, 4, 1)),
            ("日期:今年到3月", day(2026, 1, 1), day(2026, 4, 1)),
            ("date:last year to feb", day(2025, 1, 1), day(2026, 3, 1)),
            (
                "date:2 weeks ago to friday",
                day(2026, 12, 14),
                day(2026, 12, 26),
            ),
            ("日期:上周到周六", day(2026, 12, 21), day(2027, 1, 3)),
            ("日期:12月1日到周五", day(2026, 12, 1), day(2026, 12, 26)),
            ("日期:2026-12-01到周五", day(2026, 12, 1), day(2026, 12, 26)),
            ("日期:年初到周五", day(2026, 1, 1), day(2026, 12, 26)),
            ("日期:十天前到周一", day(2026, 12, 20), day(2026, 12, 29)),
            ("日期:今天到周五", day(2026, 12, 30), day(2027, 1, 2)),
            ("日期:从2026年3月到5月", day(2026, 3, 1), day(2026, 6, 1)),
            ("日期:从12月1日到5日", day(2026, 12, 1), day(2026, 12, 6)),
            ("date:from Dec 25 to 31", day(2026, 12, 25), day(2027, 1, 1)),
            (
                "date:between Dec 1 and 5",
                day(2026, 12, 1),
                day(2026, 12, 6),
            ),
            (
                "date:Oct 1 to 3 days ago",
                day(2026, 10, 1),
                day(2026, 12, 28),
            ),
            // There it is meant.
            ("日期:上周一到周三", day(2026, 12, 21), day(2026, 12, 24)),
            ("日期:上周到12月25日", day(2026, 12, 21), day(2026, 12, 26)),
            ("日期:12月到12月5日", day(2026, 12, 1), day(2026, 12, 6)),
            ("日期:去年12月到3月", day(2025, 12, 1), day(2026, 4, 1)),
            ("日期:2025年3月到5月", day(2025, 3, 1), day(2025, 6, 1)),
            ("date:5 days or older", None, day(2026, 12, 26)),
            ("date:5 days or newer", day(2026, 12, 25), None),
            // The other way round.
            ("日期:今天..昨天", day(2026, 12, 29), day(2026, 12, 31)),
            ("日期:今天..3天前", day(2026, 12, 27), day(2026, 12, 31)),
            ("date:2027..2025", day(2025, 1, 1), day(2028, 1, 1)),
        ] {
            assert_eq!(read(text), Expression::Modified(from, to), "{text}");
        }
        for text in [
            "date:2026-02-30",
            "date:2026-13",
            "date:2026-1-1-1",
            "date:2026-13-5",
            "date:de",
            "date:周八",
            "日期:28-3日",
            "日期:12月28日至3日",
            "日期:3-32日",
            "日期:2026-10-12月",
            "日期:1-13月",
            "日期:1-3月以前",
            "日期:10-12年",
            "日期:24-26年",
            "date:next week",
            "date:next friday",
            "date:Feb 30",
            "date:Dec 31-25",
            "date:Dec 202",
            "日期:下周",
            "日期:2026到",
            "date:20261340",
            "date:13-32",
            "date:2-29",
            "date:12",
            "date:last 0 days",
            "date:last 9999 years",
            "date:",
        ] {
            assert_eq!(read(text), All(vec![]), "{text}");
        }
        for (text, rest) in [
            ("date:last week 报告", "报告"),
            ("date:last 7 days 报告", "报告"),
            ("date:最近 7 天 报告", "报告"),
            ("date:2026 12 报告", "12 报告"),
            ("date:2026 年度报告", "年度报告"),
            ("date:2026 - 报告", "- 报告"),
        ] {
            let both = read(text);
            assert!(
                matches!(&both, All(parts) if parts.len() == 2 && parts[1] == words(rest)),
                "{text}: {both:?}"
            );
        }
    }

    #[test]
    fn the_end_of_a_range_depends_on_the_day() {
        let day = |year, month, day| Day::new(year, month, day).unwrap();
        for (today, text, from, to) in [
            // The first day after last week, when the last Wednesday is in that week.
            (
                day(2026, 12, 28),
                "日期:上周到周三",
                day(2026, 12, 21),
                day(2026, 12, 31),
            ),
            // There is no other such day soon.
            (
                day(2025, 6, 1),
                "日期:去年到2月29日",
                day(2024, 1, 1),
                day(2024, 3, 1),
            ),
        ] {
            let found = parse(text, today);
            assert_eq!(
                found.expression,
                Expression::Modified(Some(from), Some(to)),
                "{text}"
            );
        }
    }

    /// On whatever day they are read, ranges without a year begin on the last such day and end on
    /// the next one after that.
    #[test]
    fn ranges_without_a_year_go_on() {
        const WEEK: [(&str, &str); 7] = [
            ("周一", "monday"),
            ("星期二", "Tue"),
            ("周三", "wednesday"),
            ("礼拜四", "thursday"),
            ("周五", "Fri"),
            ("周六", "saturday"),
            ("周日", "sunday"),
        ];
        const MONTHS: [(&str, &str); 12] = [
            ("一月", "January"),
            ("二月", "Feb"),
            ("3月", "mar"),
            ("四月", "april"),
            ("5月", "May"),
            ("六月", "Jun"),
            ("七月", "july"),
            ("8月", "Aug"),
            ("九月", "sept"),
            ("十月", "october"),
            ("十一月", "Nov"),
            ("十二月", "Dec"),
        ];
        let range = |text: &str, today: Day| {
            let found = parse(text, today);
            assert_eq!(found.ignored, [""; 0], "{text} on {today:?}");
            let Expression::Modified(Some(from), Some(to)) = found.expression else {
                panic!("{text} on {today:?}: {:?}", found.expression);
            };
            // The last day is one of them here.
            (from, to.plus(-1))
        };
        let both = |chinese: String, english: String, today: Day| {
            let found = range(&chinese, today);
            assert_eq!(
                found,
                range(&english, today),
                "{chinese}, {english} on {today:?}"
            );
            let days = found.1.number() - found.0.number() + 1;
            assert!((1..=366).contains(&days), "{chinese} on {today:?}: {days}");
            assert!(
                found.0 <= today && today.plus(-366) < found.0,
                "{chinese} on {today:?}"
            );
            (found, days)
        };
        let begin = Day::new(2023, 12, 30).unwrap();
        // Every part of the year and every day of the week, also around the end of the year.
        let days = (0..4)
            .chain((4..1100).step_by(61))
            .map(|days| begin.plus(days));
        for today in days {
            for text in [
                "日期:1-1~12-31",
                "日期:1月1日到12月31日",
                "date:Jan 1 - Dec 31",
            ] {
                let (from, to) = range(text, today);
                assert_eq!((from.month, from.day), (1, 1), "{text} on {today:?}");
                assert_eq!(
                    to,
                    Day::new(from.year, 12, 31).unwrap(),
                    "{text} on {today:?}"
                );
            }
            for (first, (from, monday)) in WEEK.into_iter().enumerate() {
                for (last, (to, friday)) in WEEK.into_iter().enumerate() {
                    let texts = (
                        format!("日期:{from}到{to}"),
                        format!("date:{monday} to {friday}"),
                    );
                    let (found, days) = both(texts.0, texts.1, today);
                    let week = (found.0.weekday(), found.1.weekday());
                    assert_eq!(
                        week,
                        (first as i64, last as i64),
                        "{from} {to} on {today:?}"
                    );
                    assert!(days <= 7, "{from} {to} on {today:?}: {days}");
                }
            }
            for (first, (from, march)) in (1..).zip(MONTHS) {
                for (last, (to, may)) in (1..).zip(MONTHS) {
                    let texts = (
                        format!("日期:{from}至{to}"),
                        format!("date:{march} - {may}"),
                    );
                    let (found, _) = both(texts.0, texts.1, today);
                    let whole = (found.0.month, found.0.day, found.1.month);
                    assert_eq!(whole, (first, 1, last), "{from} {to} on {today:?}");
                    assert_eq!(found.1.plus(1).day, 1, "{from} {to} on {today:?}");
                    let (one, other) = (4, 27);
                    let texts = (
                        format!("日期:{first}-{one}..{last}-{other}"),
                        format!("date:{march} {one} to {other} {may}"),
                    );
                    let (found, _) = both(texts.0, texts.1, today);
                    let ends = [found.0, found.1].map(|day| (day.month, day.day));
                    assert_eq!(
                        ends,
                        [(first, one), (last, other)],
                        "{from} {to} on {today:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn any_text_can_be_read() {
        let parts = [
            "\"",
            "(",
            ")",
            "OR",
            "NOT",
            " ",
            "ext:",
            "size:",
            ">",
            "..",
            "1",
            "MB",
            "date:",
            "报",
            "：",
            "last",
            "kind:",
            "*",
            "-",
            "年",
            "in:",
            "“",
            "last week",
            "（",
            "；",
            ";",
            ",",
            "!",
            "！",
            "|",
            "｜",
            "\\",
            "/",
            "D:",
            "a",
            "http://",
            "tag:",
            "类型：",
            "最近",
            "7",
            "天",
            "days",
            "12/29",
            "20261229",
            ".",
            "=",
            "兆",
            "「",
            "内",
            "」",
            "，",
            "~",
            "to",
            "内",
            "Dec",
            "created:",
            "－",
            "？",
            "日期：",
            "标签：",
            "月",
            "前",
            "从",
            "至",
        ];
        let mut number = 1_u64;
        for _ in 0..60_000 {
            let mut text = String::new();
            for _ in 0..8 {
                number = number
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                text += parts[(number >> 33) as usize % parts.len()];
            }
            read(&text);
        }
    }

    #[test]
    fn long_texts_are_read_quickly() {
        /// Shorter times say little about how they grow, so what is read quickly is made longer.
        const LEAST: Duration = Duration::from_millis(6);
        const LENGTHS: [usize; 4] = [2_000, 5_000, 10_000, 20_000];
        let time = |text: &str, times: usize| {
            let began = Instant::now();
            (0..times).for_each(|_| drop(read(text)));
            began.elapsed()
        };
        for part in [
            "(",
            "NOT ",
            "-",
            "- ",
            " -a",
            "-(",
            "!\"",
            "|",
            "a|",
            "a\\",
            "a \\",
            "D:\\a ",
            "\\\\a ",
            "a (",
            "a (b) ",
            "a (b)\\",
            "*;",
            "ext:a,",
            "ext:(",
            "date: (",
            "date: ",
            "date: \"",
            "date:last ",
            "date:last 7 ",
            "size:> 1 ",
            "in: \"a",
            "2026/12 ",
            "    ",
            "/a",
            "kind:图片|",
            "date:today|last ",
            "tag:a,",
            "tag:a,\"b\",",
            "date:x 1 ",
            "「",
            "内",
            "日期：x 1 ",
            "日期：（ ",
            "日期：「",
            "十",
            "date:next week ",
            "-(a ",
            "类型：图片、x ",
            "标签：a ",
            "标签:a|",
            "size:less than ",
            "date:2 weeks ",
            "a size:5MB date:Nov ",
            "-作者： a ",
        ] {
            for start in ["", "a date: "] {
                let text = |length| format!("{start}{}", part.repeat(length / part.len()));
                // As much text in both cases: the same when it is linear, and four times as long
                // when it is quadratic. Other programs can only make them longer, so the least
                // of many times counts.
                let mut least = [Duration::MAX; 2];
                let length = LENGTHS.into_iter().find(|length| {
                    least[1] = time(&text(4 * length), 1);
                    least[1] >= LEAST
                });
                let length = length.unwrap_or(LENGTHS[3]);
                let (short, long) = (text(length), text(4 * length));
                let grows_slowly = (0..20).any(|round| {
                    // Whoever has slept is less likely to be interrupted.
                    let rest = || std::thread::sleep(Duration::from_millis(round));
                    rest();
                    least[0] = least[0].min(time(&short, 4));
                    if least[1] >= least[0] * 2 {
                        rest();
                        least[1] = least[1].min(time(&long, 1));
                    }
                    least[1] < least[0] * 2
                });
                assert!(grows_slowly, "{start}{part}: {least:?}");
            }
        }
    }
}
