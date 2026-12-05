use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let directory = PathBuf::from("assets/OfficialCapes");
    println!("cargo:rerun-if-changed={}", directory.display());
    println!(
        "cargo:rerun-if-changed={}",
        directory.join("catalog.xml").display()
    );
    let catalog = fs::read_to_string(directory.join("catalog.xml")).expect("read cape catalog");
    let xml = roxmltree::Document::parse(&catalog).expect("parse cape catalog");
    let mut capes: Vec<_> = xml
        .descendants()
        .filter(|node| node.has_tag_name("cape"))
        .collect();
    capes.sort_by(|a, b| {
        b.attribute("released")
            .cmp(&a.attribute("released"))
            .then_with(|| a.attribute("name").cmp(&b.attribute("name")))
    });
    let mut out = String::from("pub static OFFICIAL_CAPES: &[OfficialCape] = &[\n");
    for cape in capes {
        let id = cape.attribute("id").expect("cape id");
        let name = cape.attribute("name").expect("cape name");
        let released = cape.attribute("released").expect("cape date");
        let sha256 = cape.attribute("sha256").expect("cape digest");
        assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        writeln!(out, "OfficialCape {{ id: {id:?}, name: {name:?}, released: {released:?}, sha256: {sha256:?}, png: include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/assets/OfficialCapes/{id}.png\")) }},").unwrap();
    }
    out.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("capes.rs"),
        out,
    )
    .unwrap();
}
