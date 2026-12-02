use super::*;
use crate::machines::{self, SshTarget, Target};
use crate::ui::{choice, field};
use huggler::machine::railway::{CloudAgent, CloudAgentId};

pub(super) struct Fields {
    executor: tokio::runtime::Handle,
    host: Entity<InputState>,
    port: Entity<InputState>,
    checkout: Entity<InputState>,
    connecting: bool,
    railway: bool,
    railway_checkout: Entity<InputState>,
    agents: Option<Vec<CloudAgent>>,
    selected_agent: Option<CloudAgentId>,
    listing: bool,
    railway_error: Option<String>,
}

impl Fields {
    pub fn new(
        executor: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Self {
        Self {
            executor,
            host: cx.new(|cx| InputState::new(window, cx).placeholder("buildbox or user@host")),
            port: cx.new(|cx| InputState::new(window, cx).placeholder("From SSH config")),
            checkout: cx.new(|cx| {
                InputState::new(window, cx).placeholder("/home/user/projects/repository")
            }),
            connecting: false,
            railway: false,
            railway_checkout: cx.new(|cx| {
                InputState::new(window, cx).placeholder("/home/user/projects/repository")
            }),
            agents: None,
            selected_agent: None,
            listing: false,
            railway_error: None,
        }
    }
}

impl Settings {
    fn add_machine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.machines.connecting {
            return;
        }
        let host = self.machines.host.read(cx).value().trim().to_owned();
        let port = self.machines.port.read(cx).value();
        let port = if port.trim().is_empty() {
            Ok(None)
        } else {
            port.trim().parse().map(Some)
        };
        let Ok(port) = port else {
            self.error = Some("Enter a port between 1 and 65535.".into());
            cx.notify();
            return;
        };
        let target = SshTarget { host, port };
        let checkout = PathBuf::from(self.machines.checkout.read(cx).value().trim());
        if let Err(error) = target
            .validate()
            .map_err(anyhow::Error::from)
            .and_then(|()| {
                ensure!(
                    checkout.is_absolute(),
                    "Enter the absolute path to the remote Git checkout."
                );
                Ok(())
            })
        {
            self.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.open_checkout(Target::Ssh(target), checkout, window, cx);
    }

    fn list_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.machines.listing || self.machines.connecting {
            return;
        }
        self.machines.railway_error = None;
        self.machines.listing = true;
        let list = self
            .machines
            .executor
            .spawn(machines::list_railway_agents());
        cx.spawn_in(window, async move |view, cx| {
            let result = list.await;
            let _ = view.update_in(cx, |view, _, cx| {
                let fields = &mut view.machines;
                fields.listing = false;
                match result {
                    Ok(Ok(agents)) => {
                        if !agents
                            .iter()
                            .any(|agent| Some(&agent.id) == fields.selected_agent.as_ref())
                        {
                            fields.selected_agent = None;
                        }
                        fields.agents = Some(agents);
                    }
                    Ok(Err(error)) => fields.railway_error = Some(format!("{error:#}")),
                    Err(error) => fields.railway_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn connect_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.machines.listing || self.machines.connecting {
            return;
        }
        let Some(agent) = self
            .machines
            .agents
            .iter()
            .flatten()
            .find(|agent| Some(&agent.id) == self.machines.selected_agent.as_ref())
        else {
            return;
        };
        let checkout = PathBuf::from(self.machines.railway_checkout.read(cx).value().trim());
        if !checkout.is_absolute() {
            self.machines.railway_error =
                Some("Enter the absolute path to the remote Git checkout.".into());
            cx.notify();
            return;
        }
        let target = Target::Railway {
            agent: agent.id.clone(),
            name: agent.name.clone(),
        };
        self.open_checkout(target, checkout, window, cx);
    }

    fn open_checkout(
        &mut self,
        target: Target,
        checkout: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let railway = target.is_railway();
        self.machines.railway_error = None;
        self.error = None;
        self.machines.connecting = true;
        let connect = self
            .machines
            .executor
            .spawn(machines::add(target, checkout));
        cx.spawn_in(window, async move |view, cx| {
            let result = connect
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = view.update_in(cx, |view, window, cx| {
                view.machines.connecting = false;
                match result {
                    Ok((machine, connection)) => {
                        let mut prefs = view.prefs.clone();
                        if let Some(saved) = prefs
                            .machines
                            .iter_mut()
                            .find(|saved| saved.same_checkout_route(&machine))
                        {
                            *saved = machine.clone();
                        } else {
                            prefs.machines.push(machine.clone());
                        }
                        if view.persist(prefs, cx) {
                            if railway {
                                view.machines
                                    .railway_checkout
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                view.machines.selected_agent = None;
                                view.machines.agents = None;
                            } else {
                                for field in [
                                    &view.machines.host,
                                    &view.machines.port,
                                    &view.machines.checkout,
                                ] {
                                    field.update(cx, |input, cx| input.set_value("", window, cx));
                                }
                            }
                            if view.page == Page::Machines {
                                cx.emit(SettingsEvent::OpenMachine(machine, Some(connection)));
                            }
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        if railway {
                            view.machines.railway_error = Some(message);
                        } else {
                            view.error = Some(message);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn machines_panel(&self, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_4()
            .children(
                self.prefs
                    .machines
                    .iter()
                    .enumerate()
                    .map(|(index, machine)| {
                        let open = machine.clone();
                        let forget = machine.clone();
                        h_flex()
                            .gap_3()
                            .py_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .justify_between()
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_1()
                                    .child(section_title(machine.target.name().to_owned()))
                                    .child(hint(machine.checkout.display().to_string(), cx)),
                            )
                            .child(
                                Button::new(("open-machine", index))
                                    .label("Open")
                                    .small()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(SettingsEvent::OpenMachine(open.clone(), None))
                                    })),
                            )
                            .child(
                                Button::new(("forget-machine", index))
                                    .label("Forget")
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let mut prefs = view.prefs.clone();
                                        prefs.machines.retain(|saved| saved != &forget);
                                        if view.persist(prefs, cx) {
                                            cx.emit(SettingsEvent::ForgetMachine(forget.clone()));
                                        }
                                    })),
                            )
                    }),
            )
            .child(section_title("Add remote machine"))
            .child(
                h_flex()
                    .gap_2()
                    .children([("SSH", false), ("Railway", true)].map(|(title, railway)| {
                        control!(
                            title,
                            choice(title, title, self.machines.railway == railway)
                                .disabled(self.machines.connecting)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.machines.railway = railway;
                                    view.error = None;
                                    cx.notify();
                                }))
                        )
                    })),
            )
            .child(if self.machines.railway {
                self.railway_form(cx)
            } else {
                self.ssh_form(cx)
            })
    }

    fn ssh_form(&self, cx: &Context<Self>) -> Div {
        v_flex().gap_3()
            .child(hint("Start hugglerd serve on the remote machine and confirm the host in Terminal with SSH first.", cx))
            .child(h_flex().items_start().gap_3().child(div().flex_1().child(field("SSH host or alias", &self.machines.host)))
                .child(div().w(px(150.)).child(field("SSH port (optional)", &self.machines.port))))
            .child(field("Remote Git checkout", &self.machines.checkout))
            .child(control!("Add SSH machine", Button::new("add-ssh-machine").primary()
                .label(if self.machines.connecting { "Connecting…" } else { "Add machine" })
                .disabled(self.machines.connecting)
                .on_click(cx.listener(|view, _, window, cx| view.add_machine(window, cx)))))
    }

    fn railway_form(&self, cx: &Context<Self>) -> Div {
        let fields = &self.machines;
        let busy = fields.listing || fields.connecting;
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .when(fields.agents.is_some(), |row| {
                        row.child(section_title("Cloud Agents"))
                    })
                    .child(control!(
                        if fields.agents.is_some() {
                            "Refresh Cloud Agents"
                        } else {
                            "Connect existing agent"
                        },
                        Button::new("list-cloud-agents")
                            .label(match (fields.listing, fields.agents.is_some()) {
                                (true, _) => "Listing Cloud Agents…",
                                (false, true) => "Refresh",
                                (false, false) => "Connect existing agent",
                            })
                            .disabled(busy)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.list_agents(window, cx))
                            )
                    )),
            )
            .when_some(fields.agents.as_ref(), |form, agents| {
                form.when(agents.is_empty(), |form| {
                    form.child(hint(
                        "No Cloud Agents found for the signed-in Railway account.",
                        cx,
                    ))
                })
                .children(agents.iter().map(|agent| {
                    let id = agent.id.clone();
                    let selected = fields.selected_agent.as_ref() == Some(&id);
                    h_flex()
                        .gap_3()
                        .py_2()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_1()
                                .child(control!(
                                    format!("Cloud Agent/{}", agent.name),
                                    section_title(agent.name.clone())
                                ))
                                .child(hint(
                                    format!(
                                        "Project: {} · Environment: {}",
                                        agent.project.as_deref().unwrap_or(&agent.project_id.0),
                                        agent
                                            .environment
                                            .as_deref()
                                            .unwrap_or(&agent.environment_id.0),
                                    ),
                                    cx,
                                ))
                                .child(control!(
                                    format!("cloud-agent-status/{}", agent.status),
                                    hint(agent.status.clone(), cx)
                                )),
                        )
                        .child(control!(
                            format!("Select Cloud Agent/{}", agent.name),
                            Button::new(SharedString::from(format!("select-agent-{}", id.0)))
                                .small()
                                .label(if selected { "Selected" } else { "Select" })
                                .when(selected, |button| button.primary())
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.machines.selected_agent = Some(id.clone());
                                    view.machines.railway_error = None;
                                    cx.notify();
                                }))
                        ))
                }))
            })
            .when(fields.selected_agent.is_some(), |form| {
                form.child(field("Remote Git checkout", &fields.railway_checkout))
                    .child(hint(
                        "Connecting checks hugglerd and may wake the Railway VM.",
                        cx,
                    ))
                    .child(control!(
                        "Connect Railway agent",
                        Button::new("connect-railway-agent")
                            .primary()
                            .label(if fields.connecting {
                                "Checking readiness…"
                            } else {
                                "Connect and open checkout"
                            })
                            .disabled(busy)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.connect_agent(window, cx))
                            )
                    ))
            })
            .when_some(fields.railway_error.as_ref(), |form, error| {
                form.child(control!(
                    format!("railway-error/{error}"),
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error.clone())
                ))
            })
    }
}
