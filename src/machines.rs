mod view;

pub(crate) use huggler::machine::ssh::Target as SshTarget;
pub(crate) use view::RemoteProject;

use anyhow::{Context, Result, bail};
use huggler::{
    EnvironmentId, ProjectId,
    machine::{ClientError, Connection, Reply, Request, Target as MachineTarget, railway},
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Target {
    Railway {
        agent: railway::CloudAgentId,
        name: String,
    },
    // Preserve the shape of saved SSH targets.
    Ssh(SshTarget),
}

#[derive(Debug)]
struct EnvironmentMismatch(&'static str);

impl std::fmt::Display for EnvironmentMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for EnvironmentMismatch {}

fn railway_cli_error(error: &ClientError) -> bool {
    // Huggler currently returns both CLI failures and daemon rejections as Rejected.
    matches!(error, ClientError::Rejected(detail) if detail.starts_with("Railway Cloud Agent:"))
}

impl Target {
    pub fn name(&self) -> &str {
        match self {
            Self::Railway { name, .. } => name,
            Self::Ssh(target) => &target.host,
        }
    }

    pub fn is_railway(&self) -> bool {
        matches!(self, Self::Railway { .. })
    }

    fn request_error(&self, error: ClientError) -> anyhow::Error {
        if let Self::Railway { agent, .. } = self
            && (railway_cli_error(&error) || matches!(error, ClientError::Protocol))
        {
            return anyhow::Error::from(error).context(railway_daemon_help(agent));
        }
        error.into()
    }

    async fn open(&self, expected: Option<&EnvironmentId>) -> Result<Connection> {
        match self {
            Self::Ssh(target) => {
                #[cfg(all(feature = "qualification", target_os = "macos"))]
                let config = crate::qualification::scripted()
                    .then(|| std::env::var_os("HUGGLER_UI_SSH_CONFIG"))
                    .flatten()
                    .map(PathBuf::from);
                #[cfg(not(all(feature = "qualification", target_os = "macos")))]
                let config = None;

                let target = MachineTarget::Ssh {
                    host: target.host.clone(),
                    port: target.port,
                    config,
                };
                match Connection::open(&target, expected).await {
                    Err(huggler::Error::Integration(message))
                        if message
                            == "This SSH target reaches a different Huggler environment." =>
                    {
                        Err(EnvironmentMismatch(
                            "This SSH target reaches a different Huggler environment.",
                        )
                        .into())
                    }
                    result => Ok(result?),
                }
            }
            Self::Railway { agent, .. } => {
                let target = MachineTarget::RailwayCloudAgent(railway::Target {
                    agent: agent.0.clone(),
                    executable: railway_executable(),
                });
                // Opening calls check_readiness and binds the client to the daemon identity.
                let connection = Connection::open(&target, None)
                    .await
                    .with_context(|| railway_daemon_help(agent))?;
                if expected.is_some_and(|expected| expected != connection.environment()) {
                    return Err(EnvironmentMismatch(
                        "This Railway agent reaches a different Huggler environment. Add its checkout again to connect to the new environment.",
                    ).into());
                }
                Ok(connection)
            }
        }
    }
}

fn railway_executable() -> Option<PathBuf> {
    crate::settings::desktop_executable(std::path::Path::new("railway"))
}

fn railway_daemon_help(agent: &railway::CloudAgentId) -> String {
    format!(
        "Could not reach hugglerd on this Cloud Agent. Check Railway CLI sign-in with railway login. On the VM (railway ca ssh {}), put a compatible hugglerd on the SSH PATH and start hugglerd serve as the SSH user, then retry.",
        agent.0
    )
}

pub(crate) async fn list_railway_agents() -> Result<Vec<railway::CloudAgent>> {
    railway::list_agents(railway_executable().as_deref())
        .await
        .context("Could not list Cloud Agents. Install or update the Railway CLI, run railway login in Terminal, then refresh.")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedMachine {
    pub target: Target,
    pub environment: EnvironmentId,
    pub project: ProjectId,
    pub checkout: PathBuf,
}

impl SavedMachine {
    pub fn same_checkout_route(&self, other: &Self) -> bool {
        self.environment == other.environment
            && self.project == other.project
            && match (&self.target, &other.target) {
                (Target::Railway { agent, .. }, Target::Railway { agent: other, .. }) => {
                    agent == other
                }
                (Target::Ssh(target), Target::Ssh(other)) => target == other,
                _ => false,
            }
    }
}

pub(crate) async fn add(
    target: Target,
    checkout: PathBuf,
) -> Result<(SavedMachine, Arc<Connection>)> {
    let connection = target.open(None).await?;
    let reply = connection
        .client()
        .request(Request::OpenProject { checkout })
        .await
        .map_err(|error| {
            if target.is_railway()
                && matches!(error, ClientError::Rejected(_))
                && !railway_cli_error(&error)
            {
                return anyhow::Error::from(error).context(
                    "Could not open the checkout. Check the absolute Git checkout path and the SSH user's permissions.",
                );
            }
            target.request_error(error)
        })?;
    let Reply::Project(project) = reply else {
        bail!("The machine returned an incompatible project response.");
    };
    let machine = SavedMachine {
        target,
        environment: connection.environment().clone(),
        project: project.id,
        checkout: project.root,
    };
    Ok((machine, Arc::new(connection)))
}
