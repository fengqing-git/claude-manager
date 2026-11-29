//! Names in a directory: making, removing, renaming and linking them.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;

use support::{ROOT, linux, one_share, open};

const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o40000;
const S_IFLNK: u32 = 0o120000;
const S_IFIFO: u32 = 0o10000;
const S_IFCHR: u32 = 0o20000;
const S_IFBLK: u32 = 0o60000;
const S_IFSOCK: u32 = 0o140000;
const RENAME_NOREPLACE: u32 = 1;
const RENAME_EXCHANGE: u32 = 2;
const RENAME_WHITEOUT: u32 = 4;

#[test]
fn mknod_makes_only_regular_files_and_fifos() {
    let (fs, folder, root) = one_share();
    let regular = fs
        .mknod(root, "reg", S_IFREG | 0o644, 0o022)
        .expect("regular file");
    assert_eq!(regular.attr.mode & 0o170000, S_IFREG);
    assert!(fs::metadata(folder.join("reg")).expect("host").is_file());

    let fifo = fs.mknod(root, "fifo", S_IFIFO | 0o644, 0).expect("FIFO");
    assert_eq!(fifo.attr.mode & 0o170000, S_IFIFO);
    assert_eq!(fs.get_attr(fifo.node).expect("GETATTR").ino, fifo.attr.ino);
    assert_eq!(
        fs.open(fifo.node, open::RDONLY).map(drop),
        Err(linux::ENXIO)
    );

    // Only the node: tmux, ssh and language servers bind one inside the project.
    let socket = fs
        .mknod(root, "socket", S_IFSOCK | 0o600, 0)
        .expect("socket");
    assert_eq!(socket.attr.mode & 0o170000, S_IFSOCK);
    assert_eq!(socket.attr.mode & 0o777, 0o600);
    {
        use std::os::unix::fs::FileTypeExt;
        let found = fs::symlink_metadata(folder.join("socket")).expect("stat");
        assert!(found.file_type().is_socket());
    }
    fs.unlink(root, "socket").expect("UNLINK");
    let long = "s".repeat(104);
    assert_eq!(
        fs.mknod(root, &long, S_IFSOCK | 0o600, 0).map(drop),
        Err(linux::ENAMETOOLONG)
    );

    for format in [S_IFCHR, S_IFBLK, S_IFDIR] {
        assert_eq!(
            fs.mknod(root, "bad", format | 0o644, 0).map(drop),
            Err(linux::EPERM),
            "{format:o}"
        );
    }
    assert!(!folder.join("bad").exists());
}

#[test]
fn directories_can_be_made_listed_and_removed() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o750, 0o022).expect("MKDIR");
    assert_eq!(dir.attr.mode & 0o170000, S_IFDIR);
    assert_eq!(dir.attr.mode & 0o777, 0o750);
    let (inner, fh) = fs.create(dir.node, "inner").expect("CREATE");
    fs.release(inner.node, fh).expect("RELEASE");

    assert_eq!(
        fs.rmdir(root, "dir"),
        Err(linux::ENOTEMPTY),
        "39 on Linux, 66 on macOS"
    );
    fs.unlink(dir.node, "inner").expect("UNLINK");
    fs.rmdir(root, "dir").expect("RMDIR");
    assert!(!folder.join("dir").exists());
    assert_eq!(fs.unlink(root, "missing"), Err(linux::ENOENT));
}

#[test]
fn rename_moves_files_and_their_nodes() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let (file, fh) = fs.create(root, "old").expect("CREATE");
    fs.write(file.node, fh, 0, b"data").expect("WRITE");
    fs.release(file.node, fh).expect("RELEASE");

    fs.rename(root, "old", dir.node, "new").expect("RENAME");
    assert!(!folder.join("old").exists());
    assert_eq!(fs::read(folder.join("dir/new")).expect("host"), b"data");

    // The node followed the file, and works without another lookup.
    assert_eq!(fs.get_attr(file.node).expect("GETATTR").size, 4);
    let fh = fs.open(file.node, open::RDONLY).expect("OPEN");
    assert_eq!(fs.read(file.node, fh, 0, 10).expect("READ"), b"data");
    fs.release(file.node, fh).expect("RELEASE");
    assert_eq!(fs.lookup(dir.node, "new").expect("LOOKUP").node, file.node);

    assert_eq!(fs.lookup(root, "old").map(drop), Err(linux::ENOENT));
    assert_eq!(fs.rename(root, "missing", root, "x"), Err(linux::ENOENT));
}

#[test]
fn rename_over_a_file_replaces_it_and_leaves_its_node_stale() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("a"), b"from a").expect("write");
    fs::write(folder.join("b"), b"from b").expect("write");
    let a = fs.lookup(root, "a").expect("LOOKUP");
    let b = fs.lookup(root, "b").expect("LOOKUP");
    fs.rename(root, "a", root, "b").expect("RENAME");
    assert_eq!(fs::read(folder.join("b")).expect("host"), b"from a");
    assert_eq!(fs.get_attr(a.node).expect("moved node").size, 6);
    assert_eq!(fs.get_attr(b.node).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.lookup(root, "b").expect("LOOKUP").node, a.node);
}

#[test]
fn rename2_noreplace_refuses_to_overwrite() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("a"), b"from a").expect("write");
    fs::write(folder.join("b"), b"from b").expect("write");
    assert_eq!(
        fs.rename2(root, "a", root, "b", RENAME_NOREPLACE),
        Err(linux::EEXIST)
    );
    assert_eq!(fs::read(folder.join("b")).expect("host"), b"from b");
    fs.rename2(root, "a", root, "c", RENAME_NOREPLACE)
        .expect("free name");
    assert_eq!(fs::read(folder.join("c")).expect("host"), b"from a");
}

#[test]
fn rename2_exchange_swaps_both_names_and_nodes() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("a"), b"from a").expect("write");
    fs::write(folder.join("b"), b"from b!").expect("write");
    let a = fs.lookup(root, "a").expect("LOOKUP");
    let b = fs.lookup(root, "b").expect("LOOKUP");
    fs.rename2(root, "a", root, "b", RENAME_EXCHANGE)
        .expect("EXCHANGE");
    assert_eq!(fs::read(folder.join("a")).expect("host"), b"from b!");
    assert_eq!(fs::read(folder.join("b")).expect("host"), b"from a");
    assert_eq!(fs.get_attr(a.node).expect("GETATTR").size, 6);
    assert_eq!(fs.get_attr(b.node).expect("GETATTR").size, 7);
    assert_eq!(fs.lookup(root, "a").expect("LOOKUP").node, b.node);
    assert_eq!(fs.lookup(root, "b").expect("LOOKUP").node, a.node);
}

#[test]
fn rename2_refuses_other_flags() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("a"), b"x").expect("write");
    for flags in [RENAME_WHITEOUT, RENAME_NOREPLACE | RENAME_EXCHANGE, 8] {
        assert_eq!(
            fs.rename2(root, "a", root, "b", flags),
            Err(linux::EINVAL),
            "{flags}"
        );
    }
    assert!(folder.join("a").exists());
}

#[test]
fn a_moved_directory_keeps_working_for_its_children() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let (inner, fh) = fs.create(dir.node, "inner").expect("CREATE");
    fs.release(inner.node, fh).expect("RELEASE");
    fs.rename(root, "dir", root, "moved").expect("RENAME");
    assert!(fs.get_attr(inner.node).is_ok());
    let (more, fh) = fs
        .create(dir.node, "more")
        .expect("CREATE in moved directory");
    fs.release(more.node, fh).expect("RELEASE");
    assert!(folder.join("moved/more").exists());
}

#[test]
fn a_hard_link_is_the_same_node() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let (file, fh) = fs.create(root, "a").expect("CREATE");
    fs.write(file.node, fh, 0, b"linked").expect("WRITE");
    fs.release(file.node, fh).expect("RELEASE");

    let linked = fs.link(file.node, dir.node, "b").expect("LINK");
    assert_eq!(linked.node, file.node);
    assert_eq!(linked.attr.ino, file.attr.ino);
    assert_eq!(linked.attr.nlink, 2);
    assert_eq!(fs::read(folder.join("dir/b")).expect("host"), b"linked");
    assert_eq!(fs.lookup(root, "a").expect("LOOKUP").node, file.node);

    // A file with several links opens normally, which pnpm's node_modules depends on.
    let fh = fs.open(file.node, open::RDONLY).expect("OPEN");
    assert_eq!(fs.read(file.node, fh, 0, 10).expect("READ"), b"linked");
    fs.release(file.node, fh).expect("RELEASE");
}

#[test]
fn links_made_on_the_host_share_a_node() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("a"), b"x").expect("write");
    fs::hard_link(folder.join("a"), folder.join("b")).expect("link");
    let a = fs.lookup(root, "a").expect("LOOKUP");
    let b = fs.lookup(root, "b").expect("LOOKUP");
    assert_eq!(a.node, b.node);
    assert_eq!(a.attr.ino, b.attr.ino);
    assert_eq!(a.attr.nlink, 2);
}

#[test]
fn a_directory_cannot_be_hard_linked() {
    let (fs, _folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    assert_eq!(
        fs.link(dir.node, root, "other").map(drop),
        Err(linux::EPERM)
    );
    assert_eq!(fs.link(ROOT, root, "other").map(drop), Err(linux::EPERM));
}

#[test]
fn symlinks_are_stored_verbatim() {
    let (fs, folder, root) = one_share();
    let link = fs
        .symlink(root, "link", "some/relative/target")
        .expect("SYMLINK");
    assert_eq!(link.attr.mode & 0o170000, S_IFLNK);
    assert_eq!(
        fs.read_link(link.node).expect("READLINK"),
        "some/relative/target"
    );
    assert_eq!(
        fs::read_link(folder.join("link")).expect("host").to_str(),
        Some("some/relative/target")
    );
    assert_eq!(
        fs.get_attr(link.node).expect("GETATTR").mode & 0o170000,
        S_IFLNK
    );
    assert_eq!(
        fs.read_link(root),
        Err(linux::EINVAL),
        "a directory is not a symlink"
    );
    assert_eq!(fs.read_link(ROOT), Err(linux::EINVAL));
    assert_eq!(fs.symlink(root, "empty", "").map(drop), Err(linux::EINVAL));
}
