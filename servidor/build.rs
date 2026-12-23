fn main() {
    let m = std::fs::read_to_string("../android/AndroidManifest.xml").expect("AndroidManifest.xml");
    let v = m.split("versionCode=\"").nth(1).and_then(|x| x.split('"').next()).expect("versionCode");
    println!("cargo:rustc-env=VERSAO_APK={v}");
    println!("cargo:rerun-if-changed=../android/AndroidManifest.xml");
    println!("cargo:rerun-if-changed=../mudancas.json");
    println!("cargo:rerun-if-env-changed=TELAEXTRA_BASE_TESTE");
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    let _ = embed_resource::compile("res/app.rc", embed_resource::NONE);
}
