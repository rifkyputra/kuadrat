//! Removes the images old deploys leave behind. Every deployed commit builds
//! one, and on a small VPS they fill the disk.

use std::collections::HashSet;

use anyhow::{bail, Result};

use crate::exec::Executor;

/// How many of an app's most recent images survive a deploy.
const KEEP: usize = 3;

/// Remove all but the newest [`KEEP`] images built for `slug`. Never removes
/// one of `protected` (image references) or one that any container, running or
/// stopped, was created from.
///
/// Only touches the repository kuadrat builds this app into. Call it while
/// holding the app's deploy lock: a concurrent build of an old commit can
/// return an image this would be deleting.
pub async fn prune(exec: &dyn Executor, slug: &str, protected: &[&str]) -> Result<()> {
    let repository = format!("localhost/kuadrat-{slug}");
    let listed = podman(
        exec,
        &[
            "images",
            "--no-trunc",
            "--sort",
            "created",
            "--format",
            "{{.ID}} {{.Repository}} {{.Tag}}",
        ],
    )
    .await?;

    // An image has several tags, so group by ID. Podman lists newest first.
    let mut images: Vec<(&str, Vec<String>)> = Vec::new();
    for line in listed.lines() {
        let mut fields = line.split_whitespace();
        let (Some(id), Some(repo), Some(tag)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if repo != repository || tag == "<none>" {
            continue;
        }
        let reference = format!("{repo}:{tag}");
        match images.iter_mut().find(|(seen, _)| *seen == id) {
            Some((_, references)) => references.push(reference),
            None => images.push((id, vec![reference])),
        }
    }
    if images.len() <= KEEP {
        return Ok(());
    }

    let containers = podman(
        exec,
        &["ps", "--all", "--no-trunc", "--format", "{{.ImageID}}"],
    )
    .await?;
    let in_use: HashSet<&str> = containers.lines().map(|l| bare_id(l.trim())).collect();

    let mut args = vec!["rmi"];
    for (id, references) in images.iter().skip(KEEP) {
        let is_protected = references.iter().any(|r| protected.contains(&r.as_str()));
        if !is_protected && !in_use.contains(bare_id(id)) {
            args.extend(references.iter().map(String::as_str));
        }
    }
    if args.len() > 1 {
        // No `--force`: podman itself then refuses an image that came into use
        // since the listing.
        podman(exec, &args).await?;
    }
    Ok(())
}

/// `podman images` prints `sha256:<id>`, `podman ps` prints `<id>`.
fn bare_id(id: &str) -> &str {
    id.strip_prefix("sha256:").unwrap_or(id)
}

async fn podman(exec: &dyn Executor, args: &[&str]) -> Result<String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let out = exec.run("podman", &args).await?;
    if !out.success() {
        bail!("podman {} failed: {}", args[0], out.stderr.trim());
    }
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::fake::FakeExecutor;
    use crate::exec::CommandOutput;

    const IMAGES: [&str; 6] = [
        "images",
        "--no-trunc",
        "--sort",
        "created",
        "--format",
        "{{.ID}} {{.Repository}} {{.Tag}}",
    ];
    const PS: [&str; 5] = ["ps", "--all", "--no-trunc", "--format", "{{.ImageID}}"];

    fn ok(stdout: &str) -> CommandOutput {
        CommandOutput {
            status: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    /// Run `prune` for `web` and return what it passed to `podman rmi`.
    async fn removed(images: &str, in_use: &str, protected: &[&str]) -> Vec<String> {
        let exec = FakeExecutor::new();
        exec.expect("podman", ok(""));
        exec.expect_call("podman", &IMAGES, ok(images));
        exec.expect_call("podman", &PS, ok(in_use));
        prune(&exec, "web", protected).await.expect("prune");
        exec.calls()
            .into_iter()
            .filter(|(_, a)| a[0] == "rmi")
            .flat_map(|(_, a)| a[1..].to_vec())
            .collect()
    }

    /// Newest first; `e` carries two tags, as every image kuadrat builds does.
    const FIVE: &str = "\
sha256:a localhost/kuadrat-web 5-a
sha256:b localhost/kuadrat-web 4-b
sha256:c localhost/kuadrat-web 3-c
sha256:d localhost/kuadrat-web 2-d
sha256:e localhost/kuadrat-web 1
sha256:e localhost/kuadrat-web 1-e
";

    #[tokio::test]
    async fn keeps_the_newest_three_and_removes_every_tag_of_the_rest() {
        assert_eq!(
            removed(FIVE, "", &[]).await,
            [
                "localhost/kuadrat-web:2-d",
                "localhost/kuadrat-web:1",
                "localhost/kuadrat-web:1-e"
            ]
        );
    }

    #[tokio::test]
    async fn never_removes_a_protected_image_or_one_in_use() {
        assert!(removed(FIVE, "d\n", &["localhost/kuadrat-web:1-e"])
            .await
            .is_empty());
    }

    /// Other apps' images, the operator's own, and untagged layers.
    #[tokio::test]
    async fn never_touches_an_image_outside_the_apps_repository() {
        let images = format!(
            "{}sha256:f localhost/kuadrat-web-admin 1-f\n\
             sha256:g docker.io/library/alpine 3\n\
             sha256:h <none> <none>\n",
            FIVE.lines()
                .take(3)
                .map(|l| format!("{l}\n"))
                .collect::<String>()
        );
        assert!(removed(&images, "", &[]).await.is_empty());
    }
}
