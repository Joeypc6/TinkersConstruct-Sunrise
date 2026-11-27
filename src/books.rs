//! The six Mantle books (TinkerBook: `materials_and_you`, `puny_smelting`, `mighty_smelting`, `tinkers_gadgetry`,
//! `fantastic_foundry`, `encyclopedia`): using one opens its book. Their pages are the W guide's
//! (`assets/tconstruct/ae2guide/<book>/`), so the item opens the shared guide (GuideME) at that book's first page.
//! Without GuideME nothing opens. The use is the item's own (`BookItem.use`: SUCCESS, the book opened on the client), so
//! a book held against a block places nothing and does nothing else.

use mod_api::*;

const NS: &str = "tconstruct";

/// The books, by item: the guide page each opens.
pub(crate) const BOOKS: [(&str, &str); 6] = [
    ("tconstruct:materials_and_you", "materials_and_you/index.md"),
    ("tconstruct:puny_smelting", "puny_smelting/index.md"),
    ("tconstruct:mighty_smelting", "mighty_smelting/index.md"),
    ("tconstruct:tinkers_gadgetry", "tinkers_gadgetry/index.md"),
    ("tconstruct:fantastic_foundry", "fantastic_foundry/index.md"),
    ("tconstruct:encyclopedia", "encyclopedia/index.md"),
];

pub(crate) fn page_of(item: &str) -> Option<&'static str> {
    BOOKS.iter().find(|(i, _)| *i == item).map(|(_, p)| *p)
}

pub(crate) struct Book;

pub(crate) fn register(r: &mut dyn Registrar) {
    for (item, _) in BOOKS {
        let k = r.item_key(item);
        r.item_part(k, Book);
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Book {
    /// BookItem.use: the book opens on the client; both sides answer SUCCESS.
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let page = page_of(crate::smeltery::util::sid(event.stack))?;
        if let HostSide::Client(host) = host {
            mod_api::if_installed!(host, guideme, {
                guideme::api::open_page(NS, Some(page));
            });
            // Without GuideME the macro's body is left out (nothing opens).
            let _ = (NS, page);
        }
        Some(InteractionResult::Success)
    }

    /// TooltipItem: the `.tooltip` key's lines (the author).
    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_, '_>) {
        let id = crate::smeltery::util::sid(event.stack);
        if page_of(id).is_some() {
            let key = format!("item.{}.tooltip", id.replacen(':', ".", 1));
            crate::compat::push_lines(event.lines, |l| crate::smeltery::containers::block_tooltip(host, &key, l));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every book has its item and the first page of its section in the guide.
    #[test]
    fn books_have_their_items_and_pages() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (item, page) in BOOKS {
            let name = item.strip_prefix("tconstruct:").unwrap_or(item);
            assert!(root.join(format!("data/tconstruct/sunrise/item/{name}.json")).exists(), "{item} has no item file");
            assert!(root.join(format!("assets/tconstruct/ae2guide/{page}")).exists(), "{page} is not a guide page");
        }
    }

    #[test]
    fn only_books_open() {
        assert_eq!(page_of("tconstruct:encyclopedia"), Some("encyclopedia/index.md"));
        assert_eq!(page_of("tconstruct:seared_brick"), None);
    }
}
