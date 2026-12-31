use anyhow::{bail, Result};

use crate::deploy::detect::BuildPlan;
use crate::exec::Executor;

/// The image reference kuadrat builds for an app at a commit. The `localhost/`
/// prefix marks it local-only, so Quadlet's `Image=` never attempts a pull.
pub fn image_reference(slug: &str, commit: &str) -> String {
    format!("localhost/kuadrat-{slug}:{commit}")
}

/// The reference a deploy runs: the commit tag plus the start of the image's own
/// ID. A commit does not identify an image — uncommitted edits and a newer base
/// image both build something different at the same commit — and Apply restarts
/// only when the unit text changes. With the content in the tag, a different
/// image is a different unit, and the image a rollback returns to keeps a tag
/// that the next build cannot move.
pub fn content_reference(slug: &str, commit: &str, image_id: &str) -> String {
    let id = image_id.strip_prefix("sha256:").unwrap_or(image_id);
    let short: String = id.chars().take(12).collect();
    format!("{}-{short}", image_reference(slug, commit))
}

/// Build the image with `podman build`, tagged with the app's commit, then add
/// the content tag. Returns the [`content_reference`] on success; an unchanged
/// build returns the same one, so redeploying it restarts nothing.
pub async fn build(exec: &dyn Executor, plan: &BuildPlan, slug: &str) -> Result<String> {
    let image = image_reference(slug, &plan.commit);
    let out = exec
        .run(
            "podman",
            &[
                "build".to_string(),
                "-t".to_string(),
                image.clone(),
                "-f".to_string(),
                plan.containerfile.to_string_lossy().into_owned(),
                plan.context_dir.to_string_lossy().into_owned(),
            ],
        )
        .await?;
    if !out.success() {
        bail!("podman build failed: {}", out.stderr.trim());
    }

    let out = exec
        .run(
            "podman",
            &[
                "image".to_string(),
                "inspect".to_string(),
                "--format".to_string(),
                "{{.Id}}".to_string(),
                image.clone(),
            ],
        )
        .await?;
    let id = out.stdout.trim();
    if !out.success() || id.is_empty() {
        bail!(
            "reading the ID of the built image failed: {}",
            out.stderr.trim()
        );
    }

    let tagged = content_reference(slug, &plan.commit, id);
    let out = exec
        .run("podman", &["tag".to_string(), image, tagged.clone()])
        .await?;
    if !out.success() {
        bail!("podman tag failed: {}", out.stderr.trim());
    }
    Ok(tagged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deploy::detect::{detect, BuildPlan};
    use crate::exec::fake::FakeExecutor;
    use crate::exec::CommandOutput;
    use crate::fs::fake::FakeFileSystem;
    use std::path::{Path, PathBuf};

    fn plan() -> BuildPlan {
        BuildPlan {
            containerfile: PathBuf::from("/repo/Containerfile"),
            context_dir: PathBuf::from("/repo"),
            commit: "abc123".to_string(),
        }
    }

    fn ok() -> CommandOutput {
        CommandOutput {
            status: 0,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    /// Script the two calls that follow a successful `podman build`.
    fn script_tagging(exec: &FakeExecutor, id: &str, tagged: &str) {
        exec.expect_call(
            "podman",
            &[
                "image",
                "inspect",
                "--format",
                "{{.Id}}",
                "localhost/kuadrat-web:abc123",
            ],
            CommandOutput {
                stdout: format!("{id}\n"),
                ..ok()
            },
        );
        exec.expect_call(
            "podman",
            &["tag", "localhost/kuadrat-web:abc123", tagged],
            ok(),
        );
    }

    /// Two builds at one commit that differ in content (a dirty tree, a newer
    /// base image) must not share a reference, or Apply sees no change and
    /// leaves the old container running.
    #[test]
    fn a_different_image_at_the_same_commit_gets_a_different_reference() {
        let one = content_reference("web", "abc123", "sha256:0123456789abcdef");
        assert_eq!(one, "localhost/kuadrat-web:abc123-0123456789ab");
        // Podman prints image IDs with and without the algorithm prefix.
        assert_eq!(
            one,
            content_reference("web", "abc123", "0123456789abcdef"),
            "same image, same reference"
        );
        assert_ne!(one, content_reference("web", "abc123", "sha256:ffff"));
    }

    #[test]
    fn image_reference_is_namespaced_and_local() {
        assert_eq!(
            image_reference("web", "abc123"),
            "localhost/kuadrat-web:abc123"
        );
    }

    #[tokio::test]
    async fn build_invokes_podman_and_returns_the_reference() {
        let exec = FakeExecutor::new();
        exec.expect_call(
            "podman",
            &[
                "build",
                "-t",
                "localhost/kuadrat-web:abc123",
                "-f",
                "/repo/Containerfile",
                "/repo",
            ],
            ok(),
        );

        let tagged = "localhost/kuadrat-web:abc123-0123456789ab";
        script_tagging(&exec, "sha256:0123456789abcdef", tagged);
        let image = build(&exec, &plan(), "web").await.expect("build");
        assert_eq!(image, tagged);
    }

    #[tokio::test]
    async fn build_fails_when_podman_fails() {
        let exec = FakeExecutor::new();
        exec.expect_call(
            "podman",
            &[
                "build",
                "-t",
                "localhost/kuadrat-web:abc123",
                "-f",
                "/repo/Containerfile",
                "/repo",
            ],
            CommandOutput {
                status: 1,
                stdout: String::new(),
                stderr: "build step failed".into(),
            },
        );

        let err = build(&exec, &plan(), "web").await.unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("build"), "message was: {msg}");
        assert!(msg.contains("build step failed"), "message was: {msg}");
    }

    #[tokio::test]
    async fn detect_then_build_produces_the_expected_image_reference() {
        let fsys = FakeFileSystem::new();
        fsys.insert("/repo/Containerfile", "FROM alpine\n");
        let exec = FakeExecutor::new();
        exec.expect_call(
            "git",
            &[
                "-c",
                "safe.directory=/repo",
                "-C",
                "/repo",
                "rev-parse",
                "HEAD",
            ],
            CommandOutput {
                status: 0,
                stdout: "abc123\n".to_string(),
                stderr: String::new(),
            },
        );

        let plan = detect(&exec, &fsys, Path::new("/repo"))
            .await
            .expect("detect");

        exec.expect_call(
            "podman",
            &[
                "build",
                "-t",
                "localhost/kuadrat-web:abc123",
                "-f",
                "/repo/Containerfile",
                "/repo",
            ],
            ok(),
        );

        let tagged = "localhost/kuadrat-web:abc123-0123456789ab";
        script_tagging(&exec, "sha256:0123456789abcdef", tagged);
        let image = build(&exec, &plan, "web").await.expect("build");
        assert_eq!(image, tagged);
    }
}
