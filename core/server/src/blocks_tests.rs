use super::*;
use crate::swarog::test_images::holds;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let d = std::env::temp_dir().join(format!("koval_blocks_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn the_setting_names_files() {
    let all = parse_installed(" meson=/a/koval-block-meson-1.squashfs, gfortran=/b ,").unwrap();
    assert_eq!(all.keys().collect::<Vec<_>>(), ["gfortran", "meson"]);
    assert_eq!(all["meson"], Path::new("/a/koval-block-meson-1.squashfs"));
    assert!(parse_installed("").unwrap().is_empty());
    for bad in ["meson", "meson=a", "=/a", "Meson=/a", "a b=/a", "../x=/a", "a=/a,a=/b"] {
        assert!(parse_installed(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_list_of_blocks_holds_names_only() {
    assert_eq!(of_file("[image]\nblocks = [\"meson\", \"gcc-15\"]\n").unwrap(), names(&["meson", "gcc-15"]));
    assert!(of_file("[c]\nsource_dir = \"a\"\n").unwrap().is_empty());
    for (bad, why) in [
        ("[image]\nblock = [\"meson\"]\n", "unknown field"),
        ("[image]\nblocks = \"meson\"\n", "koval.toml [image]"),
        ("[image]\nblocks = [\"/etc/x\"]\n", "not the name of a block"),
        ("[image]\nblocks = [\"a\\nb\"]\n", "not the name of a block"),
        ("[image]\nblocks = [\"a\",\"b\",\"c\",\"d\",\"e\",\"f\",\"g\",\"h\",\"i\"]\n", "too many blocks: 9"),
    ] {
        assert!(of_file(bad).unwrap_err().contains(why), "{bad}");
    }
    assert!(validate(&names(&["", "x"])).is_err() && validate(&["a".repeat(33)]).is_err());
}

#[test]
fn whoever_asked_first_is_named_and_the_order_is_that_of_the_names() {
    let of_file = names(&["nasm", "a"]);
    let all = wanted(Some("meson.build"), ("recipe", &of_file), &names(&["meson", "a", "b"]));
    let all: Vec<_> = all.iter().map(|(n, s)| (n.as_str(), s.as_str())).collect();
    assert_eq!(all, [("a", "recipe [image] blocks"), ("b", "build request (blocks)"), ("meson", "meson.build"), ("nasm", "recipe [image] blocks")]);
    assert!(wanted(None, ("koval.toml", &[]), &[]).is_empty());
}

#[test]
fn a_block_has_to_be_there_and_made_for_the_image() {
    let d = Dir::new();
    let (image, file) = (d.0.join("image"), d.0.join("block"));
    std::fs::write(&image, "image").unwrap();
    std::fs::write(&file, [7; 1024]).unwrap();
    let installed: Installed = [("meson".to_string(), file.clone())].into();
    let choose = |name: &str, installed: &Installed| choose(wanted(None, ("koval.toml", &names(&[name])), &[]), installed, image.as_path().into());
    let refused = |words: &str| {
        let e = choose("meson", &installed).unwrap_err();
        assert!(e.contains(words), "{words}: {e:?}");
    };
    holds(&image, PACKAGES, "libc6:amd64\t2.41-12\nlibc6:i386\t2.40-1\npython3\t3.13.5-1\npython3-yaml\t6\n");
    holds(&file, MANIFEST, r#"{"format":1,"name":"meson","needs":{"python3":"3.13.5-1","libc6":"2.41-12"}}"#);
    let all = choose("meson", &installed).unwrap();
    let sha256 = crate::sandbox::cached_sha256(&file).unwrap();
    assert_eq!((all[0].sha256.as_str(), all[0].bytes, all[0].identity()), (sha256.as_str(), 1024, format!(" block:meson={sha256}")));

    assert!(choose("nasm", &installed).unwrap_err().contains("koval.toml [image] blocks: this server has no block nasm (it has meson)"));
    assert!(choose("nasm", &Installed::new()).unwrap_err().contains("and no other"));
    for (manifest, words) in [
        (r#"{"format":1,"name":"meson","needs":{"python3":"3.13.5-2"}}"#, "with python3 3.13.5-2, and this one has 3.13.5-1"),
        (r#"{"format":1,"name":"meson","needs":{"python":"3.13.5-1"}}"#, "this one has none"),
        (r#"{"format":1,"name":"other","needs":{}}"#, "is no block of that name"),
        (r#"{"format":2,"name":"meson","needs":{}}"#, "is no block of that name"),
        ("{}", "is no block of that name"),
    ] {
        holds(&file, MANIFEST, manifest);
        refused(words);
    }
    holds(&file, MANIFEST, r#"{"format":1,"name":"meson","needs":{}}"#);
    // What no disk can be, before a machine starts.
    for (bytes, words) in [(vec![], "cannot be a disk: 0 bytes"), (vec![7; 1000], "cannot be a disk: 1000 bytes")] {
        std::fs::write(&file, bytes).unwrap();
        refused(words);
    }
    std::fs::remove_file(&file).unwrap();
    refused("the block meson cannot be read");
}

/// What the machine gets is what the key names, or nothing.
#[test]
fn a_block_that_changed_after_the_plan_is_not_given() {
    let d = Dir::new();
    let (file, to) = (d.0.join("block"), d.0.join("copy"));
    std::fs::write(&file, [7; 1024]).unwrap();
    let block = Block { name: "meson".into(), file: file.clone(), sha256: crate::sandbox::cached_sha256(&file).unwrap(), bytes: 1024, source: String::new() };
    block.copy(&to).unwrap();
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(&to).unwrap();
    // A file of its own, as `koval-jail` wants it, and not a second name of the installed one.
    assert_eq!((m.nlink(), m.mode() & 0o777, std::fs::read(&to).unwrap()), (1, 0o600, vec![7; 1024]));
    assert!(block.copy(&to).is_err(), "never over a file that is there");
    std::fs::remove_file(&to).unwrap();
    std::fs::write(&file, [8; 1024]).unwrap();
    assert!(block.copy(&to).unwrap_err().contains("was changed while this was built"));
    assert!(!to.exists());
}
