// The two workspaces share transport and simulator sources. The driver ABI
// belongs to the pinned workspace and cannot be switched by a Cargo feature.
fn main() {
    println!("cargo::rerun-if-changed={}", file!());
    println!("cargo::rustc-check-cfg=cfg(public_phy)");
    println!("cargo::rustc-cfg=public_phy");
}
