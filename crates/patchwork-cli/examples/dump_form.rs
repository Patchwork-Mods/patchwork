use patchwork_core::{Patchwork, paths::Paths};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pw = patchwork_builtin::register(Patchwork::builder(Paths::from_env().unwrap()))
        .open()
        .unwrap();
    let p = pw.find_profile(&a[1]).unwrap();
    let v = pw
        .mod_options(&p, &a[2], Some("smf.options"), None)
        .unwrap();
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
}
