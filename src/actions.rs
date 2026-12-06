//! Actions sur les processus : signaux, suspension, priorité.

use anyhow::{Result, anyhow, bail};
use sysinfo::{Pid as SPid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};

use crate::model::Pid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Demande d'arrêt propre (SIGTERM / fermeture sous Windows).
    Terminate,
    /// Arrêt forcé (SIGKILL / TerminateProcess).
    Kill,
    /// Suspension (SIGSTOP) — Unix uniquement.
    Suspend,
    /// Reprise (SIGCONT) — Unix uniquement.
    Resume,
    /// Rechargement de configuration (SIGHUP) — Unix uniquement.
    Hangup,
    /// Interruption (SIGINT).
    Interrupt,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Terminate => "Terminer (SIGTERM)",
            Action::Kill => "Tuer (SIGKILL)",
            Action::Suspend => "Suspendre (SIGSTOP)",
            Action::Resume => "Reprendre (SIGCONT)",
            Action::Hangup => "Recharger (SIGHUP)",
            Action::Interrupt => "Interrompre (SIGINT)",
        }
    }

    pub fn all() -> &'static [Action] {
        &[
            Action::Terminate,
            Action::Kill,
            Action::Interrupt,
            Action::Hangup,
            Action::Suspend,
            Action::Resume,
        ]
    }

    fn signal(self) -> Signal {
        match self {
            Action::Terminate => Signal::Term,
            Action::Kill => Signal::Kill,
            Action::Suspend => Signal::Stop,
            Action::Resume => Signal::Continue,
            Action::Hangup => Signal::Hangup,
            Action::Interrupt => Signal::Interrupt,
        }
    }
}

pub fn send(pid: Pid, action: Action) -> Result<()> {
    let mut sys = System::new().map_err(|e| anyhow!("{e}"))?;
    let spid = SPid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[spid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let proc_ = sys
        .process(spid)
        .ok_or_else(|| anyhow!("processus {pid} introuvable"))?;
    match proc_.kill_with(action.signal()) {
        Some(true) => Ok(()),
        Some(false) => bail!("échec de l'envoi : permissions insuffisantes ?"),
        None if action == Action::Terminate => {
            // Pas de SIGTERM sur cette plateforme : arrêt standard.
            if proc_.kill() {
                Ok(())
            } else {
                bail!("échec de l'arrêt : permissions insuffisantes ?")
            }
        }
        None => bail!(
            "« {} » n'est pas pris en charge sur cette plateforme",
            action.label()
        ),
    }
}

/// Priorité exprimée en valeur `nice` Unix (-20 = plus prioritaire, 19 = moins prioritaire).
/// Sous Windows, elle est convertie en classe de priorité.
pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
    imp::set_priority(pid, nice.clamp(-20, 19))
}

pub fn get_priority(pid: Pid) -> Option<i32> {
    imp::get_priority(pid)
}

#[cfg(unix)]
mod imp {
    use super::*;

    pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
        // SAFETY : appel système sans pointeur ; les erreurs sont lues via errno.
        let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            bail!("setpriority : {err} (baisser le nice nécessite les droits administrateur)");
        }
        Ok(())
    }

    pub fn get_priority(pid: Pid) -> Option<i32> {
        // getpriority peut légitimement renvoyer -1 : on vérifie errno.
        unsafe {
            *libc_errno() = 0;
            let v = libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t);
            if v == -1 && *libc_errno() != 0 {
                None
            } else {
                Some(v)
            }
        }
    }

    #[cfg(target_os = "linux")]
    unsafe fn libc_errno() -> *mut i32 {
        unsafe { libc::__errno_location() }
    }
    #[cfg(not(target_os = "linux"))]
    unsafe fn libc_errno() -> *mut i32 {
        unsafe { libc::__error() }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
        HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
    };

    pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
        let class = match nice {
            i32::MIN..=-15 => HIGH_PRIORITY_CLASS,
            -14..=-1 => ABOVE_NORMAL_PRIORITY_CLASS,
            0 => NORMAL_PRIORITY_CLASS,
            1..=14 => BELOW_NORMAL_PRIORITY_CLASS,
            _ => IDLE_PRIORITY_CLASS,
        };
        // SAFETY : handle ouvert puis refermé dans la même portée.
        unsafe {
            let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
            if h.is_null() {
                bail!("OpenProcess : {}", std::io::Error::last_os_error());
            }
            let ok = SetPriorityClass(h, class);
            CloseHandle(h);
            if ok == 0 {
                bail!("SetPriorityClass : {}", std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub fn get_priority(pid: Pid) -> Option<i32> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let c = GetPriorityClass(h);
            CloseHandle(h);
            match c {
                HIGH_PRIORITY_CLASS => Some(-15),
                ABOVE_NORMAL_PRIORITY_CLASS => Some(-5),
                NORMAL_PRIORITY_CLASS => Some(0),
                BELOW_NORMAL_PRIORITY_CLASS => Some(5),
                IDLE_PRIORITY_CLASS => Some(19),
                _ => None,
            }
        }
    }
}
