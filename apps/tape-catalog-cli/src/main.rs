fn main() {
    let store = tape_store::InMemoryStore::default();
    let _catalog = tape_catalog::CatalogEngine::new(store);
    println!("tape-catalog-cli: catalog test harness");
}
