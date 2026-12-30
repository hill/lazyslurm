use anyhow::{Context, Result};
use async_trait::async_trait;
use std::process::Command;
use tokio::process::Command as TokioCommand;

use crate::slurm::executor::SlurmExecutor;

fn sacct_args(user: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-X",
        "-n",
        "-P",
        "--format=JobID,JobName,State,ExitCode,Elapsed,Start,End",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    match user {
        Some(user) => {
            args.push("-u".to_string());
            args.push(user.to_string());
        }
        None => {
            args.push("-a".to_string());
        }
    }

    args
}

fn sacct_job_args(job_id: &str) -> Vec<&str> {
    // No -X: MaxRSS only appears on the per-step rows.
    // -a so inspecting another user's job (e.g. under --all) isn't filtered out.
    vec![
        "-a",
        "-j",
        job_id,
        "-n",
        "-P",
        "--format=JobID,JobName,User,Account,Partition,NodeList,AllocCPUS,ReqMem,MaxRSS,TotalCPU,State,ExitCode,Submit,Start,End,Elapsed,WorkDir",
    ]
}

pub struct SlurmProcess;

#[async_trait]
impl SlurmExecutor for SlurmProcess {
    async fn squeue(&self, user: Option<&str>, partition: Option<&str>) -> Result<String> {
        let mut cmd = TokioCommand::new("squeue");

        if let Some(user) = user {
            cmd.arg("-u").arg(user);
        }

        if let Some(partition) = partition {
            cmd.arg("-p").arg(partition);
        }

        cmd.arg("--format=%i,%j,%u,%t,%M,%N,%P,%l");

        let output = cmd.output().await.context("Failed to execute squeue")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("squeue failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn scontrol_show_job(&self, job_id: &str) -> Result<String> {
        let output = TokioCommand::new("scontrol")
            .arg("show")
            .arg("job")
            .arg(job_id)
            .output()
            .await
            .context("Failed to execute scontrol")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("scontrol show job failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn scancel(&self, job_id: &str) -> Result<()> {
        let output = TokioCommand::new("scancel")
            .arg(job_id)
            .output()
            .await
            .context("Failed to execute scancel")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("scancel failed: {}", stderr);
        }

        Ok(())
    }

    async fn sinfo_nodes(&self) -> Result<String> {
        // host|state|cpus A/I/O/T|memory|free mem|gres|partition
        let output = TokioCommand::new("sinfo")
            .args(["-h", "-N", "-o", "%n|%T|%C|%m|%e|%G|%P"])
            .output()
            .await
            .context("Failed to execute sinfo")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("sinfo failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn sinfo_partitions(&self) -> Result<String> {
        // partition|availability|nodes A/I/O/T|time limit
        let output = TokioCommand::new("sinfo")
            .args(["-h", "-s", "-o", "%P|%a|%F|%l"])
            .output()
            .await
            .context("Failed to execute sinfo")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("sinfo failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn sacct(&self, user: Option<&str>) -> Result<String> {
        let output = TokioCommand::new("sacct")
            .args(sacct_args(user))
            .output()
            .await
            .context("Failed to execute sacct")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("sacct failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn sacct_job(&self, job_id: &str) -> Result<String> {
        let output = TokioCommand::new("sacct")
            .args(sacct_job_args(job_id))
            .output()
            .await
            .context("Failed to execute sacct")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("sacct failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn sshare(&self, user: Option<&str>) -> Result<String> {
        let mut cmd = TokioCommand::new("sshare");
        cmd.args([
            "-P",
            "-n",
            "-o",
            "Account,User,RawShares,NormShares,RawUsage,EffectvUsage,FairShare",
        ]);

        match user {
            Some(user) => {
                cmd.arg("-U").arg("-u").arg(user);
            }
            None => {
                cmd.arg("-a");
            }
        }

        let output = cmd.output().await.context("Failed to execute sshare")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("sshare failed: {}", stderr);
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

pub fn check_slurm_available() -> bool {
    Command::new("which")
        .arg("squeue")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sacct_passes_all_users_flag_when_no_user_filter() {
        let args = sacct_args(None);
        assert!(
            args.iter().any(|a| a == "-a"),
            "expected -a in sacct args when user is None, got: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-u"),
            "did not expect -u in sacct args when user is None, got: {args:?}"
        );
    }

    #[test]
    fn sacct_passes_user_flag_when_user_filter_set() {
        let args = sacct_args(Some("alice"));
        let u_pos = args.iter().position(|a| a == "-u");
        assert_eq!(
            u_pos.and_then(|i| args.get(i + 1)).map(String::as_str),
            Some("alice"),
            "expected -u alice in sacct args, got: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-a"),
            "did not expect -a in sacct args when user is set, got: {args:?}"
        );
    }

    #[test]
    fn sacct_job_includes_all_users_flag() {
        let args = sacct_job_args("48100");
        assert!(
            args.contains(&"-a"),
            "expected -a in sacct_job args so other users' jobs can be inspected, got: {args:?}"
        );
        let j_pos = args.iter().position(|a| *a == "-j");
        assert_eq!(
            j_pos.and_then(|i| args.get(i + 1)).copied(),
            Some("48100")
        );
    }
}
