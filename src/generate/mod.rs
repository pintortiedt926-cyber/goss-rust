use std::collections::BTreeMap;

use serde::Serialize;

use crate::config::loader::load_raw_config;
use crate::config::{GossConfig, StoreFormat, marshal_value, write_config_atomic};
use crate::error::{GossError, Result, SafetyLimits};
use crate::platform::{AddrConfig, DnsConfig, HttpConfig, RealSystem, SystemProvider};
use crate::resources::{
    AddOptions, AddrResource, CommandResource, DnsResource, FileResource, GossfileResource,
    GroupResource, HttpResource, InterfaceResource, KernelParamResource, Meta, MountResource,
    PackageResource, PortResource, ProcessResource, ServiceResource, UserResource,
    single_resource_map,
};

/// Adds one or more resources of `resource_type` (key or Go name) to `file_path`.
pub fn add_resources(
    file_path: &str,
    resource_type: &str,
    keys: &[String],
    opts: &AddOptions,
    package_manager: &str,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    let sys = RealSystem::new(package_manager, *limits);
    add_resources_with_sys(file_path, resource_type, keys, opts, &sys, announce, limits)
}

pub fn add_resources_with_sys(
    file_path: &str,
    resource_type: &str,
    keys: &[String],
    opts: &AddOptions,
    sys: &dyn SystemProvider,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    let (mut cfg, format) = load_raw_config(file_path, limits)?;

    for key in keys {
        match resource_type {
            "addr" | "Addr" => {
                let sa = sys.addr(
                    key,
                    AddrConfig {
                        timeout_ms: opts.timeout_ms,
                        local_address: opts.local_address.clone(),
                    },
                );
                let mut res =
                    AddrResource::from_system(sa.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.addrs,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Addr", &res.id, &res, format, announce);
                cfg.addrs.insert(res.id.clone(), res);
            }
            "command" | "Command" => {
                let sc = sys.command(key, opts.timeout_ms);
                let mut res =
                    CommandResource::from_system(sc.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.commands,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Command", &res.id, &res, format, announce);
                cfg.commands.insert(res.id.clone(), res);
            }
            "dns" | "DNS" => {
                let sd = sys.dns(
                    key,
                    DnsConfig {
                        timeout_ms: opts.timeout_ms,
                        server: opts.server.clone(),
                    },
                );
                let mut res =
                    DnsResource::from_system(sd.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.dns,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "DNS", &res.id, &res, format, announce);
                cfg.dns.insert(res.id.clone(), res);
            }
            "file" | "File" => {
                let sf = sys.file(key);
                let mut res =
                    FileResource::from_system(sf.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.files,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "File", &res.id, &res, format, announce);
                cfg.files.insert(res.id.clone(), res);
            }
            "group" | "Group" => {
                let sg = sys.group(key);
                let mut res =
                    GroupResource::from_system(sg.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.groups,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Group", &res.id, &res, format, announce);
                cfg.groups.insert(res.id.clone(), res);
            }
            "package" | "Package" => {
                let sp = sys.package(key);
                let mut res =
                    PackageResource::from_system(sp.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.packages,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Package", &res.id, &res, format, announce);
                cfg.packages.insert(res.id.clone(), res);
            }
            "port" | "Port" => {
                let sp = sys.port(key);
                let mut res =
                    PortResource::from_system(sp.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.ports,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Port", &res.id, &res, format, announce);
                cfg.ports.insert(res.id.clone(), res);
            }
            "process" | "Process" => {
                let sp = sys.process(key);
                let mut res =
                    ProcessResource::from_system(sp.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.processes,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Process", &res.id, &res, format, announce);
                cfg.processes.insert(res.id.clone(), res);
            }
            "service" | "Service" => {
                let ss = sys.service(key);
                let mut res =
                    ServiceResource::from_system(ss.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.services,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Service", &res.id, &res, format, announce);
                cfg.services.insert(res.id.clone(), res);
            }
            "user" | "User" => {
                let su = sys.user(key);
                let mut res =
                    UserResource::from_system(su.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.users,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "User", &res.id, &res, format, announce);
                cfg.users.insert(res.id.clone(), res);
            }
            "goss" | "gossfile" | "Gossfile" => {
                let mut res = GossfileResource {
                    path: key.clone(),
                    ..Default::default()
                };
                preserve_meta(
                    &cfg.gossfiles,
                    &res.path,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Gossfile", &res.path, &res, format, announce);
                cfg.gossfiles.insert(res.path.clone(), res);
            }
            "kernel-param" | "KernelParam" => {
                let sk = sys.kernel_param(key);
                let mut res = KernelParamResource::from_system(sk.as_ref(), opts)
                    .map_err(GossError::System)?;
                preserve_meta(
                    &cfg.kernel_params,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "KernelParam", &res.id, &res, format, announce);
                cfg.kernel_params.insert(res.id.clone(), res);
            }
            "mount" | "Mount" => {
                let sm = sys.mount(key, opts.timeout_ms.max(1000));
                let mut res =
                    MountResource::from_system(sm.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.mounts,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Mount", &res.id, &res, format, announce);
                cfg.mounts.insert(res.id.clone(), res);
            }
            "interface" | "Interface" => {
                let si = sys.interface(key);
                let mut res =
                    InterfaceResource::from_system(si.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.interfaces,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "Interface", &res.id, &res, format, announce);
                cfg.interfaces.insert(res.id.clone(), res);
            }
            "http" | "HTTP" => {
                let sh = sys.http(
                    key,
                    HttpConfig {
                        timeout_ms: opts.timeout_ms,
                        allow_insecure: opts.allow_insecure,
                        no_follow_redirects: opts.no_follow_redirects,
                        username: opts.username.clone(),
                        password: opts.password.clone(),
                        proxy: opts.proxy.clone(),
                        ..Default::default()
                    },
                );
                let mut res =
                    HttpResource::from_system(sh.as_ref(), opts).map_err(GossError::System)?;
                preserve_meta(
                    &cfg.https,
                    &res.id,
                    |o| (&o.title, &o.meta),
                    &mut res.title,
                    &mut res.meta,
                );
                print_added(file_path, "HTTP", &res.id, &res, format, announce);
                cfg.https.insert(res.id.clone(), res);
            }
            other => return Err(GossError::UndefinedResource(other.to_string())),
        }
    }

    write_config_atomic(file_path, &cfg, format)
}

/// Automatically detects matching resources (file, group, package, port, process + listening ports,
/// service, user) and adds them to `file_path`, matching `add.go:AutoAddResources`.
pub fn autoadd_resources(
    file_path: &str,
    keys: &[String],
    package_manager: &str,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    let sys = RealSystem::new(package_manager, *limits);
    autoadd_resources_with_sys(file_path, keys, &sys, announce, limits)
}

pub fn autoadd_resources_with_sys(
    file_path: &str,
    keys: &[String],
    sys: &dyn SystemProvider,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    let (mut cfg, format) = load_raw_config(file_path, limits)?;
    let default_opts = AddOptions::default();

    for key in keys {
        autoadd_one(
            file_path,
            &mut cfg,
            key,
            sys,
            &default_opts,
            format,
            announce,
        )?;
    }

    write_config_atomic(file_path, &cfg, format)
}

fn autoadd_one(
    file_path: &str,
    cfg: &mut GossConfig,
    key: &str,
    sys: &dyn SystemProvider,
    opts: &AddOptions,
    format: StoreFormat,
    announce: bool,
) -> Result<()> {
    // file (only if key contains '/' or '\' on Windows)
    let looks_like_path = key.contains('/') || (cfg!(windows) && key.contains('\\'));
    if looks_like_path {
        let sf = sys.file(key);
        if sf.exists().unwrap_or(false)
            && let Ok(mut res) = FileResource::from_system(sf.as_ref(), opts)
        {
            preserve_meta(
                &cfg.files,
                &res.id,
                |o| (&o.title, &o.meta),
                &mut res.title,
                &mut res.meta,
            );
            print_added(file_path, "File", &res.id, &res, format, announce);
            cfg.files.insert(res.id.clone(), res);
        }
    }

    // group
    let sg = sys.group(key);
    if sg.exists().unwrap_or(false)
        && let Ok(mut res) = GroupResource::from_system(sg.as_ref(), opts)
    {
        preserve_meta(
            &cfg.groups,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "Group", &res.id, &res, format, announce);
        cfg.groups.insert(res.id.clone(), res);
    }

    // package
    let sp = sys.package(key);
    if sp.exists().unwrap_or(false)
        && let Ok(mut res) = PackageResource::from_system(sp.as_ref(), opts)
    {
        preserve_meta(
            &cfg.packages,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "Package", &res.id, &res, format, announce);
        cfg.packages.insert(res.id.clone(), res);
    }

    // port
    let sport = sys.port(key);
    if sport.exists().unwrap_or(false)
        && let Ok(mut res) = PortResource::from_system(sport.as_ref(), opts)
    {
        preserve_meta(
            &cfg.ports,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "Port", &res.id, &res, format, announce);
        cfg.ports.insert(res.id.clone(), res);
    }

    // process + any listening ports owned by matching PIDs
    let sproc = sys.process(key);
    if sproc.exists().unwrap_or(false)
        && let Ok(mut res) = ProcessResource::from_system(sproc.as_ref(), opts)
    {
        preserve_meta(
            &cfg.processes,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "Process", &res.id, &res, format, announce);
        cfg.processes.insert(res.id.clone(), res);

        if let Ok(pids) = sproc.pids()
            && !pids.is_empty()
        {
            let ports = sys.ports_with_pids();
            let mut port_keys: Vec<String> = ports.keys().cloned().collect();
            port_keys.sort();
            for pid in pids {
                let pid_s = pid.to_string();
                for port_key in &port_keys {
                    if let Some(entries) = ports.get(port_key)
                        && entries.iter().any(|e| e.pid == pid_s)
                    {
                        let pprov = sys.port(port_key);
                        if pprov.exists().unwrap_or(false)
                            && let Ok(mut pres) = PortResource::from_system(pprov.as_ref(), opts)
                        {
                            preserve_meta(
                                &cfg.ports,
                                &pres.id,
                                |o| (&o.title, &o.meta),
                                &mut pres.title,
                                &mut pres.meta,
                            );
                            print_added(file_path, "Port", &pres.id, &pres, format, announce);
                            cfg.ports.insert(pres.id.clone(), pres);
                        }
                    }
                }
            }
        }
    }

    // service
    let ss = sys.service(key);
    if ss.exists().unwrap_or(false)
        && let Ok(mut res) = ServiceResource::from_system(ss.as_ref(), opts)
    {
        preserve_meta(
            &cfg.services,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "Service", &res.id, &res, format, announce);
        cfg.services.insert(res.id.clone(), res);
    }

    // user
    let su = sys.user(key);
    if su.exists().unwrap_or(false)
        && let Ok(mut res) = UserResource::from_system(su.as_ref(), opts)
    {
        preserve_meta(
            &cfg.users,
            &res.id,
            |o| (&o.title, &o.meta),
            &mut res.title,
            &mut res.meta,
        );
        print_added(file_path, "User", &res.id, &res, format, announce);
        cfg.users.insert(res.id.clone(), res);
    }

    Ok(())
}

fn preserve_meta<T>(
    map: &BTreeMap<String, T>,
    key: &str,
    extract: impl Fn(&T) -> (&String, &Option<Meta>),
    dst_title: &mut String,
    dst_meta: &mut Option<Meta>,
) {
    if let Some(old) = map.get(key) {
        let (t, m) = extract(old);
        *dst_title = t.clone();
        *dst_meta = m.clone();
    }
}

fn print_added<T: Serialize>(
    file_path: &str,
    type_name: &str,
    id: &str,
    res: &T,
    format: StoreFormat,
    announce: bool,
) {
    if !announce {
        return;
    }
    let wrapped = single_resource_map(id, res);
    if let Ok(encoded) = marshal_value(&wrapped, format) {
        println!("Adding {type_name} to '{file_path}':\n\n{encoded}\n");
    }
}
