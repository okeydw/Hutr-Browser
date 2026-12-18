use super::*;
use serde_json::json;

#[test]
fn import_parent_only_reads_direct_children_and_keeps_assignments() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut list = Library::default();
    let profile = Uuid::new_v4();
    for folder in ["a", "b", "a/nested", "unrelated/deeper"] {
        let directory = root.path().join(folder);
        std::fs::create_dir_all(&directory)?;
        let data = json!({"name":folder,"manifest_version":3,"version":"1"});
        std::fs::write(directory.join("manifest.json"), serde_json::to_vec(&data)?)?;
    }
    list = list.with_import(&root.path().join("a/manifest.json"))?;
    list.0[0].profiles.insert(profile);
    let next = list.with_import(root.path())?;
    assert_eq!(next.0.len(), 2);
    assert_eq!(next.0[1].name, "b");
    assert!(next.0[0].profiles.contains(&profile));
    assert!(next.0[1].profiles.is_empty());
    assert!(next.with_import(root.path()).is_err());
    std::fs::write(root.path().join("b/manifest.json"), "{}")?;
    assert!(list.with_import(root.path()).is_err());
    assert_eq!(list.0.len(), 1);
    Ok(())
}

#[test]
fn extension_ids_distinguish_directories_and_revisions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut keys = BTreeSet::new();
    for name in ["one", "two"] {
        let directory = temp.path().join(name);
        std::fs::create_dir(&directory)?;
        for version in ["1", "2"] {
            let file = directory.join("manifest.json");
            let data = json!({"name":"Example","manifest_version":3,"version":version});
            std::fs::write(&file, serde_json::to_vec(&data)?)?;
            let id = Extension::inspect(&file)?.id();
            assert_eq!(Extension::inspect(&directory)?.id(), id);
            assert!(keys.insert(id));
        }
    }
    Ok(())
}

#[test]
fn extension_selection_is_atomic_and_does_not_overwrite_newer_changes() -> Result<()> {
    use crate::manager::Manager;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let manager = Manager::open(root.into(), None, true, 4)?;
    let mut library = Library::default();
    for name in ["a", "b"] {
        let path = root.join(name);
        std::fs::create_dir(&path)?;
        let data = json!({"manifest_version":3,"name":name,"version":"1"});
        std::fs::write(path.join("manifest.json"), serde_json::to_vec(&data)?)?;
        library.add(Extension::inspect(&path)?)?;
    }
    library.replace(root, &Library::default())?;
    let a = library.0[0].id();
    let b = library.0[1].id();
    let first = manager.save("profile", None, json!({"name":"First"}))?;
    let second = manager.save("profile", None, json!({"name":"Second"}))?;
    let isolated = manager.save(
        "profile",
        None,
        json!({"name":"Guest","settings":{"runtime":"isolated"}}),
    )?;
    assert_eq!(manager.set_profile_extensions(&[first, second], &[a])?, 2);
    let snapshot = Library::load(root)?;
    assert!(manager
        .patch_profile_extensions(&[first], &[], &[], None)
        .is_err());
    assert!(manager
        .patch_profile_extensions(&[first], &[a], &[a], None)
        .is_err());
    assert!(manager
        .patch_profile_extensions(&[first], &[b], &[a, a], None)
        .is_err());
    assert!(manager
        .patch_profile_extensions(&[first, Uuid::new_v4()], &[b], &[a], None)
        .is_err());
    assert!(manager
        .patch_profile_extensions(&[first], &[b], &[Uuid::new_v4()], None)
        .is_err());
    assert!(snapshot == Library::load(root)?);
    manager.patch_profile_extensions(&[second], &[b], &[], None)?;
    manager.patch_profile_extensions(&[first], &[], &[a], Some(&snapshot))?;
    let merged = Library::load(root)?;
    assert_eq!(merged.0[0].profiles, [second].into());
    assert_eq!(merged.0[1].profiles, [second].into());
    assert!(manager
        .patch_profile_extensions(&[first, second], &[a], &[b], Some(&snapshot))
        .is_err());
    assert!(merged == Library::load(root)?);
    manager.patch_profile_extensions(&[first, second], &[a], &[b], Some(&merged))?;
    assert!(snapshot == Library::load(root)?);
    let stale = Library::default();
    assert!(stale.replace(root, &library).is_err());
    let previous = std::fs::read(root.join("extensions.json"))?;
    let info = serde_json::to_value(manager.profile_extensions(first)?)?;
    assert!(info[0]["enabled"] == true && info[1]["enabled"] == false);
    assert!(
        info[0].get("path").is_none()
            && info[0].get("digest").is_none()
            && info[0].get("profiles").is_none()
    );
    assert!(manager.set_profile_extensions(&[], &[a]).is_err());
    assert!(manager
        .set_profile_extensions(&[first, first], &[a])
        .is_err());
    assert!(manager.set_profile_extensions(&[first], &[b, b]).is_err());
    assert!(manager
        .set_profile_extensions(&[first], &[Uuid::new_v4()])
        .is_err());
    assert!(manager
        .set_profile_extensions(&[first, Uuid::new_v4()], &[])
        .is_err());
    manager.set_profile_extensions(&[first, isolated], &[a])?;
    assert!(manager.profile_extensions(isolated)?[0].enabled);
    manager.set_profile_extensions(&[isolated], &[])?;
    assert_eq!(std::fs::read(root.join("extensions.json"))?, previous);
    manager.set_archived(vec![second], true)?;
    assert!(manager
        .set_profile_extensions(&[first, second], &[])
        .is_err());
    assert!(manager.profile_extensions(second).is_err());
    manager.set_archived(vec![second], false)?;
    std::fs::write(root.join("b/manifest.json"), "{}")?;
    assert!(manager
        .patch_profile_extensions(&[first, second], &[b], &[a], None)
        .is_err());
    assert!(manager.set_profile_extensions(&[first], &[b]).is_err());
    assert_eq!(std::fs::read(root.join("extensions.json"))?, previous);
    std::fs::remove_file(root.join("a/manifest.json"))?;
    assert_eq!(manager.set_profile_extensions(&[first], &[])?, 1);
    assert!(!manager.profile_extensions(first)?[0].enabled);
    assert!(manager.profile_extensions(second)?[0].enabled);
    Ok(())
}

#[test]
fn choices_per_profile_and_changed_manifest() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("manifest.json");
    let data =
        json!({"name":"Example","manifest_version":3,"version":"1.0","permissions":["activeTab"]});
    std::fs::write(&file, serde_json::to_vec(&data)?)?;
    let mut list = Library::default();
    list.add(Extension::inspect(&file)?)?;
    assert!(list.add(Extension::inspect(temp.path())?).is_err());
    let profile = Uuid::new_v4();
    list.0[0].profiles.insert(profile);
    list.save(temp.path())?;
    let reloaded = Library::load(temp.path())?;
    assert!(reloaded.0[0].access.contains("activeTab"));
    assert_eq!(reloaded.enabled(profile)?.len(), 1);
    assert!(reloaded.enabled(Uuid::new_v4())?.is_empty());
    std::fs::write(&file, serde_json::to_vec_pretty(&data)?)?;
    assert!(reloaded.enabled(profile).is_err());
    assert!(reloaded.enabled(Uuid::new_v4())?.is_empty());
    Ok(())
}

#[test]
#[ignore = "read explicitly supplied extension manifests"]
fn supplied_manifests() -> Result<()> {
    let location = PathBuf::from(std::env::var("HUTR_TEST_EXTENSIONS")?);
    let list = Library::default().with_import(&location)?;
    for extension in &list.0 {
        println!(
            "{} {} · {} permissions",
            extension.name,
            extension.version,
            extension.access.len()
        );
    }
    assert_eq!(list.0.len(), 2);
    assert_eq!(
        list.0.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["MY.IP", "SITE.IP"]
    );
    assert!(list.0.iter().all(|e| e.profiles.is_empty()));
    Ok(())
}
