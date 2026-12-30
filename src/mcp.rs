//! `flyleaf mcp`: lets an AI assistant read books over the Model Context
//! Protocol (JSON-RPC, one message per line on standard input and output).
//!
//! The assistant can list books, look at pages (as a picture plus a text
//! description) and leave comments. It cannot change what is on a page.
//! Comments are not written into the book file, which the app may have open:
//! they are queued next to it and the app merges them in.

use std::io::{BufRead, Write};

use base64::Engine as _;
use serde_json::{Value, json};

use crate::book::{self, Book, Element, Kind};
use crate::export::{self, Scope};
use crate::handover::Handover;
use crate::render;

const PROTOCOL: &str = "2025-06-18";
const AUTHOR_COLOR: [u8; 3] = [0xD9, 0x77, 0x57];

fn tools() -> Value {
    let read_only = json!({ "readOnlyHint": true });
    json!([
        {
            "name": "list_books",
            "description": "List the user's Flyleaf books (whiteboard notebooks) with their ids.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        },
        {
            "name": "get_outline",
            "description": "List the sections and pages of a book, with ids and open comment counts.",
            "inputSchema": {
                "type": "object",
                "properties": { "book": { "type": "string", "description": "Book id or title" } },
                "required": ["book"],
            },
            "annotations": read_only,
        },
        {
            "name": "view_page",
            "description": "Look at one page: returns a picture of the page and a text description of everything on it (labels, widget hierarchy, connections) with its comments. Use this to understand sketches, diagrams and interface mock-ups.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "book": { "type": "string", "description": "Book id or title" },
                    "page": { "type": "string", "description": "Page id or title" },
                },
                "required": ["book", "page"],
            },
            "annotations": read_only,
        },
        {
            "name": "view_image",
            "description": "Look at one picture on a page by itself and in full detail, for example to read small text in a screenshot. view_page lists the pictures of a page with their ids.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "book": { "type": "string", "description": "Book id or title" },
                    "page": { "type": "string", "description": "Page id or title" },
                    "image": { "type": "string", "description": "Image id, as listed by view_page" },
                },
                "required": ["book", "page", "image"],
            },
            "annotations": read_only,
        },
        {
            "name": "read_book",
            "description": "Text description of a whole book or one section, without pictures. Use view_page to see a page.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "book": { "type": "string", "description": "Book id or title" },
                    "section": { "type": "string", "description": "Optional section id or title" },
                },
                "required": ["book"],
            },
            "annotations": read_only,
        },
        {
            "name": "add_comment",
            "description": "Attach a comment to a page or a section of a book. The comment appears in Flyleaf's Comments panel under your name. This is the only change you can make.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "book": { "type": "string", "description": "Book id or title" },
                    "target": { "type": "string", "description": "Id or title of the page or section" },
                    "text": { "type": "string" },
                },
                "required": ["book", "target", "text"],
            },
        },
    ])
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("Missing \"{key}\"."))
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn open(name: &str) -> Result<Book, String> {
    let books = book::list_books();
    let found = books
        .iter()
        .find(|b| b.id == name)
        .or_else(|| books.iter().find(|b| same(&b.title, name)))
        .ok_or_else(|| format!("No book called \"{name}\". Use list_books to see what exists."))?;
    Book::load_with_inbox(&found.id).map_err(|e| format!("Could not open that book: {e}"))
}

/// Resolve a page by id or title.
fn page_id(book: &Book, name: &str) -> Result<String, String> {
    let outline = book.outline();
    let pages = || outline.iter().flat_map(|c| c.pages.iter());
    pages()
        .find(|p| p.id == name)
        .or_else(|| pages().find(|p| same(&p.title, name)))
        .map(|p| p.id.clone())
        .ok_or_else(|| format!("No page called \"{name}\". Use get_outline to see the pages."))
}

fn images(book: &Book, page: &str) -> Vec<Element> {
    book.elements(page).into_iter().filter(|el| el.kind == Kind::Image).collect()
}

fn section_id(book: &Book, name: &str) -> Option<String> {
    let outline = book.outline();
    outline
        .iter()
        .find(|c| c.id == name)
        .or_else(|| outline.iter().find(|c| same(&c.title, name)))
        .map(|c| c.id.clone())
}

fn text(body: impl Into<String>) -> Value {
    json!([{ "type": "text", "text": body.into() }])
}

fn call(name: &str, args: &Value, author: &str) -> Result<Value, String> {
    match name {
        "list_books" => {
            let books = book::list_books();
            if books.is_empty() {
                return Ok(text("There are no books yet."));
            }
            let mut out = String::new();
            let library = crate::library::Library::load();
            for b in books {
                let folder = library.trail_name(library.place(&b.id));
                let folder = if folder.is_empty() { folder } else { format!(", in folder \"{folder}\"") };
                out += &format!("- \"{}\" (id {}){folder}, {} page(s), changed {}\n", b.title, b.id, b.pages, book::ago(b.modified));
            }
            Ok(text(out))
        }
        "get_outline" => {
            let book = open(arg(args, "book")?)?;
            let comments = book.comments();
            let open_on = |id: &str| comments.iter().filter(|c| c.target == id && !c.resolved).count();
            let mut out = format!("# {}\n", book.title());
            for section in book.outline() {
                let inside = book.outline().iter().find(|c| c.id == section.parent).map(|c| format!(", inside section \"{}\"", c.title)).unwrap_or_default();
                out += &format!("\nSection \"{}\" (id {}){inside}, {} open comment(s)\n", section.title, section.id, open_on(&section.id));
                for page in &section.pages {
                    out += &format!("- Page \"{}\" (id {}), {} open comment(s)\n", page.title, page.id, open_on(&page.id));
                }
            }
            Ok(text(out))
        }
        "view_page" => {
            let book = open(arg(args, "book")?)?;
            let page = page_id(&book, arg(args, "page")?)?;
            let mut described = export::markdown(&book, &Scope::Page(page.clone()));
            let images = images(&book, &page);
            if !images.is_empty() {
                described += "\n\nPictures on this page, to open in full detail with view_image:\n";
                for el in images {
                    let r = el.rect();
                    described += &format!(
                        "- id {}: at ({:.0}, {:.0}), size {:.0} × {:.0}\n",
                        el.id, r.left(), r.top(), r.width(), r.height()
                    );
                }
            }
            let mut content = vec![json!({ "type": "text", "text": described })];
            match render::png(&book, &page) {
                Ok(png) => content.push(json!({
                    "type": "image",
                    "data": base64::engine::general_purpose::STANDARD.encode(png),
                    "mimeType": "image/png",
                })),
                Err(e) => content.push(json!({ "type": "text", "text": format!("(The picture could not be drawn: {e})") })),
            }
            Ok(Value::Array(content))
        }
        "view_image" => {
            let book = open(arg(args, "book")?)?;
            let page = page_id(&book, arg(args, "page")?)?;
            let id = arg(args, "image")?;
            let el = images(&book, &page).into_iter().find(|el| el.id == id).ok_or_else(|| {
                format!("No picture with id \"{id}\" on that page. Use view_page to see which there are.")
            })?;
            let (mime, bytes) =
                render::picture(&book, &el).map_err(|e| format!("Could not open that picture: {e}"))?;
            Ok(json!([{
                "type": "image",
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                "mimeType": mime,
            }]))
        }
        "read_book" => {
            let book = open(arg(args, "book")?)?;
            let scope = match args.get("section").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                Some(name) => Scope::Section(
                    section_id(&book, name).ok_or_else(|| format!("No section called \"{name}\"."))?,
                ),
                None => Scope::Book,
            };
            Ok(text(export::markdown(&book, &scope)))
        }
        "add_comment" => {
            let mut book = open(arg(args, "book")?)?;
            let name = arg(args, "target")?;
            let body = arg(args, "text")?;
            let target = page_id(&book, name)
                .ok()
                .or_else(|| section_id(&book, name))
                .ok_or_else(|| format!("No page or section called \"{name}\"."))?;
            book.take_outbox();
            book.add_comment(&target, author, AUTHOR_COLOR, body.trim());
            book.queue_external().map_err(|e| format!("Could not save the comment: {e}"))?;
            Ok(text("Comment added. It shows up in Flyleaf's Comments panel within a few seconds if the book is open."))
        }
        _ => Err(format!("Unknown tool \"{name}\".")),
    }
}

/// Serve requests until the assistant closes the connection.
pub fn run() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut author = "AI assistant".to_owned();
    let mut handover = Handover::new();
    // The assistant's opening message, for a newer Flyleaf that takes over.
    let mut hello: Option<String> = None;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let error = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } });
            let _ = writeln!(stdout, "{error}");
            let _ = stdout.flush();
            continue;
        };
        // Notifications carry no id and get no answer.
        let id = msg.get("id").filter(|id| !id.is_null());
        let updated = handover.check(hello.as_deref());
        // The newer one may have other tools than those the assistant knows.
        let news = updated && hello.is_some();
        if msg.get("method").and_then(Value::as_str) == Some("initialize") {
            if let Some(name) = msg.pointer("/params/clientInfo/name").and_then(Value::as_str) {
                crate::assistants::started_by(name);
                // "claude-ai" and friends read better as a person-like name.
                author = if name.to_ascii_lowercase().contains("claude") { "Claude".to_owned() } else { name.to_owned() };
            }
            hello = Some(line.clone());
        }

        let reply = match handover.forward(&line, id, &mut stdout) {
            Some(Ok(())) => None,
            // Not answered from here instead: it may have been half done.
            Some(Err(_)) => id.map(|id| {
                let error = json!({ "code": -32603, "message": "Flyleaf was just being updated. Try again." });
                json!({ "jsonrpc": "2.0", "id": id, "error": error })
            }),
            None => id.map(|id| answer(&msg, id, &author)),
        };
        if let Some(reply) = reply {
            if writeln!(stdout, "{reply}").is_err() {
                break;
            }
        }
        if news {
            let changed = json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });
            let _ = writeln!(stdout, "{changed}");
        }
        if stdout.flush().is_err() {
            break;
        }
    }
}

fn answer(msg: &Value, id: &Value, author: &str) -> Value {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": { "name": "flyleaf", "title": "Flyleaf", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Flyleaf is the user's whiteboard notebook app. Books contain sections, sections contain pages, and pages hold sketches, diagrams, notes and interface mock-ups. Start with list_books, then get_outline, then view_page to see a page, and view_image for the details of a picture on it. You can leave feedback with add_comment; you cannot edit pages.",
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Ok(match call(name, &args, author) {
                Ok(content) => json!({ "content": content, "isError": false }),
                Err(message) => json!({ "content": text(message), "isError": true }),
            })
        }
        _ => Err(json!({ "code": -32601, "message": format!("Method not found: {method}") })),
    };
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    }
}
