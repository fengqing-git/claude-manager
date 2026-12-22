use super::*;

fn guest_user() -> UserRecord {
    UserRecord {
        name: "copy-user".into(),
        uid: 501,
        gid: 20,
        home: "/Users/copy-user".into(),
    }
}

#[test]
fn copied_nic_keeps_original_identity_while_runtime_and_gateway_are_independent() {
    let source = Uuid::from_u128(41);
    let copied = Uuid::from_u128(42);
    let dir = InstanceDir::new(Path::new("/private/owned/instances"), copied);
    let resources = Resources {
        cpus: 2,
        memory_mib: 2048,
        disk_bytes: 16 << 30,
    };
    let spec = vm_spec_with_network_identity(
        copied,
        source,
        None,
        &resources,
        &dir,
        ShareSet::default(),
        &guest_user(),
        &cm_model::HardwareProfile::default(),
    );
    assert_eq!(spec.id, copied.to_string());
    assert_eq!(spec.nics.len(), 1);
    assert_eq!(
        spec.nics[0].mac,
        MacAddress::for_instance(&source.to_string())
    );
    assert_ne!(
        spec.nics[0].mac,
        MacAddress::for_instance(&copied.to_string())
    );
    assert_eq!(spec.seed_disk, dir.seed());
    assert_eq!(spec.state_dir, dir.vm());
    assert_eq!(
        spec.hardware.as_ref().unwrap().nic.mac,
        spec.nics[0].mac.to_string()
    );
    assert_ne!(gateway_mac(source), gateway_mac(copied));
    // Its seed's meta-data still names the source.
    assert_eq!(spec.seed_identity, Some(source));
}

#[test]
fn a_recorded_seed_mac_is_used_by_both_the_nic_and_hardware_profile() {
    let id = Uuid::from_u128(42);
    let dir = InstanceDir::new(Path::new("/private/owned/instances"), id);
    let resources = Resources {
        cpus: 2,
        memory_mib: 2048,
        disk_bytes: 16 << 30,
    };
    let spec = vm_spec_with_network_identity(
        id,
        Uuid::from_u128(41),
        Some("aa:bb:cc:00:00:01"),
        &resources,
        &dir,
        ShareSet::default(),
        &guest_user(),
        &cm_model::HardwareProfile::default(),
    );
    assert_eq!(spec.nics[0].mac.to_string(), "aa:bb:cc:00:00:01");
    assert_eq!(spec.hardware.as_ref().unwrap().nic.mac, "aa:bb:cc:00:00:01");
}

#[test]
fn ordinary_accounts_keep_the_existing_network_identity() {
    let id = Uuid::from_u128(42);
    let dir = InstanceDir::new(Path::new("/private/owned/instances"), id);
    let resources = Resources {
        cpus: 2,
        memory_mib: 2048,
        disk_bytes: 16 << 30,
    };
    let spec = vm_spec(
        id,
        &resources,
        &dir,
        ShareSet::default(),
        &guest_user(),
        &cm_model::HardwareProfile::default(),
    );
    assert_eq!(spec.nics[0].mac, MacAddress::for_instance(&id.to_string()));
    assert_eq!(spec.id, id.to_string());
    assert_eq!(spec.seed_identity, None);
}

#[test]
fn an_account_in_a_location_runs_from_its_own_folder_there() {
    let id = Uuid::from_u128(0xab);
    let location = crate::DiskLocation {
        id: Uuid::from_u128(1),
        root: "/disk/Claude Manager Linux".into(),
        profile: cm_model::Profile::Dev,
    };
    let dir = InstanceDir::new(Path::new("/private/owned/instances"), id).at(Some(location));
    let resources = Resources {
        cpus: 2,
        memory_mib: 2048,
        disk_bytes: 16 << 30,
    };
    let spec = vm_spec(
        id,
        &resources,
        &dir,
        ShareSet::default(),
        &guest_user(),
        &cm_model::HardwareProfile::default(),
    );
    // The Windows service tells an account in a location by exactly this spelling.
    let folder = "/disk/Claude Manager Linux/00000000-0000-0000-0000-0000000000ab";
    assert_eq!(spec.state_dir, Path::new(folder));
    assert_eq!(spec.root_disk, Path::new(folder).join("disk.img"));
    assert_eq!(spec.seed_disk, Path::new(folder).join("seed.img"));
}
