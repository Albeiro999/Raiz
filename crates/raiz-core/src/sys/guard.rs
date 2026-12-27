//! Cambiar archivos como administrador en carpetas donde escribe cualquiera.
//!
//! Raíz mueve y borra con permisos de administrador dentro de Temp, AppData o ProgramData. Un
//! programa sin permisos podría cambiar allí una carpeta por un enlace a otra (`C:\Windows`,
//! por ejemplo) justo entre que Raíz la mira y la toca. Por eso todo cambio pasa por [`pin`]:
//! sigue la ruta sin fiarse de los enlaces de otras cuentas, abre la carpeta de forma que nadie
//! pueda moverla ni cambiarla (ni a ella ni a las de encima) y comprueba con Windows que es la
//! que tenía que ser. Lo que no cuadra no se toca.

use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_ENCRYPTION_FAILED, ERROR_NO_MORE_FILES, ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, DeleteAce, GetAce, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetSecurityDescriptorSacl, INHERITED_ACE,
    IsWellKnownSid, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
    SECURITY_ATTRIBUTES, UNPROTECTED_DACL_SECURITY_INFORMATION, WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    COPY_FILE_ALLOW_DECRYPTED_DESTINATION, COPY_FILE_COPY_SYMLINK, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo,
    FileIdBothDirectoryInfo, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLongPathNameW, MoveFileExW, OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use crate::store;

use super::session::{local_text, sid_text};
use super::windows::{Handle, from_wide, last_error, to_wide};

/// Dueño de los archivos de Windows.
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
/// Solo SYSTEM y los administradores, sin heredar los permisos de ProgramData.
const PRIVATE_SDDL: &str = "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.to_string())
}

/// Ruta para Windows tal cual está escrita: con `\\?\` no recorta puntos ni espacios finales
/// (`abc.` y `abc` son dos archivos distintos) ni tiene límite de longitud.
pub(super) fn exact(p: &str) -> PathBuf {
    let b = p.as_bytes();
    if p.starts_with(r"\\?\") {
        PathBuf::from(p)
    } else if let Some(rest) = p.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{rest}"))
    } else if b.len() >= 3 && b[1] == b':' && b[2] == b'\\' {
        PathBuf::from(format!(r"\\?\{p}"))
    } else {
        PathBuf::from(p)
    }
}

/// Como [`exact`], pero solo con `\\?\` si hace falta: con ese prefijo no todas las versiones
/// traducen los nombres cortos (`PROGRA~1`).
pub(super) fn plain(p: &str) -> PathBuf {
    let odd = p.len() >= 248 || p.split('\\').any(|s| s.ends_with(['.', ' ']) && s != "." && s != "..");
    if odd { exact(p) } else { PathBuf::from(p) }
}

/// Carpeta y nombre. La carpeta de `C:\x` es `C:\`.
pub(super) fn split(path: &str) -> Option<(&str, &str)> {
    let path = if path.len() > 3 { path.trim_end_matches('\\') } else { path };
    let i = path.rfind('\\')?;
    let name = &path[i + 1..];
    let parent = if i == 2 { &path[..3] } else { &path[..i] };
    (!name.is_empty() && !parent.is_empty()).then_some((parent, name))
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!(r"{dir}\{name}") }
}

/// Abre un archivo o carpeta sin seguirlo si es un enlace.
fn open(path: &str, access: u32, share: u32) -> io::Result<Handle> {
    let w = to_wide(exact(path));
    // SAFETY: `w` termina en NUL; sin atributos de seguridad ni plantilla.
    let h = unsafe {
        CreateFileW(w.as_ptr(), access, share, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut())
    };
    Handle::new(h).ok_or_else(last_error)
}

fn basic_info(h: &Handle) -> io::Result<FILE_BASIC_INFO> {
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: estructura de salida con su tamaño.
    let ok = unsafe { GetFileInformationByHandleEx(h.0, FileBasicInfo, (&raw mut info).cast(), size_of::<FILE_BASIC_INFO>() as u32) };
    if ok == 0 { Err(last_error()) } else { Ok(info) }
}

fn strip_prefix(s: String) -> String {
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s),
    }
}

/// Ruta que Windows da a lo que está abierto, ya sin enlaces.
fn final_path(h: &Handle) -> io::Result<String> {
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `buf` tiene la capacidad indicada.
    let n = unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
    if n == 0 || n >= buf.len() { Err(last_error()) } else { Ok(strip_prefix(from_wide(&buf[..n]))) }
}

/// La misma ruta con los nombres largos de cada carpeta.
pub(super) fn long_name(path: &str) -> Option<String> {
    let w = to_wide(plain(path));
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `w` termina en NUL; `buf` tiene la capacidad indicada.
    let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| strip_prefix(from_wide(&buf[..n])))
}

// ================================================================== Dueños y permisos

/// ¿El dueño es Windows o los administradores? Una cuenta sin permisos no puede hacer que lo
/// suyo parezca de ellos.
pub(super) fn owned_by_admin(path: &str) -> bool {
    let Ok(h) = open(path, READ_CONTROL, SHARE_ALL) else { return false };
    let mut owner: PSID = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `owner` apunta dentro de `sd`, que se libera después de usarlo.
    unsafe {
        let r = GetSecurityInfo(h.0, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut sd);
        let ok = r == ERROR_SUCCESS
            && !owner.is_null()
            && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(owner, WinLocalSystemSid) != 0
                || sid_text(owner).as_deref() == Some(TRUSTED_INSTALLER));
        if !sd.is_null() {
            LocalFree(sd);
        }
        ok
    }
}

/// Quién puede entrar en una carpeta y su nivel de confianza, en texto. Si es un enlace, los del enlace.
pub(super) fn permissions(path: &str) -> Option<String> {
    text_of(path, DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION)
}

fn text_of(path: &str, what: u32) -> Option<String> {
    Descriptor::of(&open(path, READ_CONTROL, SHARE_ALL).ok()?, what).ok()?.text(what)
}

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(sddl: &str) -> io::Result<Self> {
        let w = to_wide(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: texto terminado en NUL; `sd` se libera en `drop`.
        let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) };
        if ok == 0 { Err(last_error()) } else { Ok(Self(sd)) }
    }

    /// El de algo abierto.
    fn of(h: &Handle, what: u32) -> io::Result<Self> {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `h` se abrió con READ_CONTROL; `sd` se libera en `drop`.
        let r = unsafe { GetSecurityInfo(h.0, SE_FILE_OBJECT, what, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut sd) };
        if r == ERROR_SUCCESS { Ok(Self(sd)) } else { Err(io::Error::from_raw_os_error(r as i32)) }
    }

    fn text(&self, what: u32) -> Option<String> {
        let mut out: *mut u16 = std::ptr::null_mut();
        // SAFETY: descriptor válido; `out` recibe una cadena que libera `local_text`.
        unsafe {
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(self.0, SDDL_REVISION_1, what, &mut out, std::ptr::null_mut());
            (ok != 0 && !out.is_null()).then(|| local_text(out))
        }
    }

    fn dacl(&self) -> io::Result<*mut ACL> {
        let (mut present, mut defaulted) = (0, 0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: descriptor válido; `acl` apunta dentro de él.
        let ok = unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted) };
        if ok == 0 || present == 0 || acl.is_null() { Err(last_error()) } else { Ok(acl) }
    }

    /// El nivel de confianza, si dice alguno. Apunta dentro del descriptor.
    fn label(&self) -> *mut ACL {
        let (mut present, mut defaulted) = (0, 0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: descriptor válido; `acl` apunta dentro de él.
        let ok = unsafe { GetSecurityDescriptorSacl(self.0, &mut present, &mut acl, &mut defaulted) };
        if ok == 0 || present == 0 { std::ptr::null_mut() } else { acl }
    }

    /// ¿Dice que no hereda nada de la carpeta de encima?
    fn alone(&self) -> bool {
        let (mut control, mut revision) = (0, 0);
        // SAFETY: descriptor válido y variables de salida.
        unsafe { GetSecurityDescriptorControl(self.0, &mut control, &mut revision) != 0 && control & SE_DACL_PROTECTED != 0 }
    }

    /// Vale mientras viva el descriptor.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: lo reservó Windows para liberarlo así.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// Crea una carpeta nueva con los permisos de [`PRIVATE_SDDL`].
fn new_private(path: &std::path::Path) -> io::Result<()> {
    let sd = Descriptor::new(PRIVATE_SDDL)?;
    let sa = sd.attributes();
    let w = to_wide(path);
    // SAFETY: `w` termina en NUL; `sa` y su descriptor viven durante la llamada.
    if unsafe { CreateDirectoryW(w.as_ptr(), &sa) } == 0 { Err(last_error()) } else { Ok(()) }
}

/// ¿Tiene justo los permisos de [`PRIVATE_SDDL`]?
pub(super) fn is_private(path: &str) -> bool {
    // Recién creada, Windows no le pone «AI».
    text_of(path, DACL_SECURITY_INFORMATION).is_some_and(|t| PRIVATE_SDDL.ends_with(&t.replacen("D:P(", "D:PAI(", 1)))
}

/// Vuelve a dar a algo, y a lo que tiene dentro, los permisos que se heredan de la carpeta en la que está.
/// Los suyos propios no cambian.
pub(super) fn inherit_again(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    let h = open(&path.to_string_lossy(), READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES, SHARE_ALL)?;
    let sd = Descriptor::of(&h, DACL_SECURITY_INFORMATION)?;
    // A un enlace no se le tocan, que podrían ser los de su destino. Y lo que no hereda no ha perdido nada.
    if basic_info(&h)?.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || sd.alone() {
        return Ok(());
    }
    let acl = sd.dacl()?;
    // SAFETY: la lista vive en `sd`, que es nuestro. Se recorre desde el final, así quitar uno no cambia el
    // número de los que faltan por mirar.
    unsafe {
        for i in (0..u32::from((*acl).AceCount)).rev() {
            let mut ace = std::ptr::null_mut();
            if GetAce(acl, i, &mut ace) == 0 || (u32::from((*ace.cast::<ACE_HEADER>()).AceFlags) & INHERITED_ACE != 0 && DeleteAce(acl, i) == 0) {
                return Err(last_error());
            }
        }
        let what = DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION;
        let r = SetSecurityInfo(h.0, SE_FILE_OBJECT, what, std::ptr::null_mut(), std::ptr::null_mut(), acl, std::ptr::null());
        if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) }
    }
}

/// Crea una carpeta que solo pueden abrir los administradores, o le devuelve esos permisos si
/// ya era suya. Si la puso otra cuenta (o es un enlace), la aparta con otro nombre.
pub(super) fn create_private_dir(path: &str) -> io::Result<()> {
    for n in 0..20 {
        let Err(e) = new_private(&exact(path)) else { return Ok(()) };
        if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(e);
        }
        let md = std::fs::symlink_metadata(exact(path))?;
        let normal = md.file_attributes() & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == FILE_ATTRIBUTE_DIRECTORY;
        if normal && owned_by_admin(path) {
            // Ponérselos otra vez cambiaría los de lo que tiene dentro, aunque sean los mismos.
            if is_private(path) {
                return Ok(());
            }
            let sd = Descriptor::new(PRIVATE_SDDL)?;
            let plain = to_wide(path);
            // SAFETY: `plain` termina en NUL y la lista de permisos vive en `sd`.
            let r = unsafe {
                SetNamedSecurityInfoW(
                    plain.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    sd.dacl()?,
                    std::ptr::null(),
                )
            };
            return if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) };
        }
        move_new(&exact(path), &exact(&format!("{path}.apartada-{}-{n}", std::process::id())))?;
    }
    Err(refused("no se pudo preparar la carpeta de Raíz"))
}

// ================================================================== Sujetar carpetas

/// Carpeta abierta de forma que nadie puede moverla, borrarla ni cambiarla por un enlace, ni a
/// ella ni a las que la contienen, mientras viva este valor.
pub(super) struct Pin {
    _handle: Handle,
    /// Ruta sin enlaces.
    real: String,
}

impl Pin {
    pub(super) fn child(&self, name: &str) -> PathBuf {
        exact(&join(&self.real, name))
    }
}

/// Ruta de una carpeta con sus enlaces ya seguidos. Solo sigue los que puso un administrador y los de las apps de la Store
/// que viven en otro disco, que Windows hace con la cuenta del usuario: llevan a la misma carpeta de allí, y la ruta de esa
/// se mira igual que esta.
fn resolve(dir: &str, depth: u32) -> io::Result<String> {
    if depth > 8 {
        return Err(refused("demasiados enlaces seguidos"));
    }
    let mut parts = dir.split('\\');
    let drive = parts.next().filter(|d| d.len() == 2 && d.ends_with(':')).ok_or_else(|| refused("solo se cambian cosas en unidades de este equipo"))?;
    let mut cur = format!(r"{drive}\");
    for name in parts.filter(|n| !n.is_empty()) {
        if matches!(name, "." | "..") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let next = join(&cur, name);
        let md = std::fs::symlink_metadata(exact(&next))?;
        if !md.file_type().is_symlink() {
            cur = next;
            continue;
        }
        let to = strip_prefix(std::fs::read_link(exact(&next))?.to_string_lossy().into_owned());
        if !owned_by_admin(&next) && !store::is_away(&next, &to) {
            return Err(refused("la ruta pasa por un enlace que no puso un administrador"));
        }
        cur = if to.starts_with("Volume{") {
            // Un disco montado en una carpeta: la carpeta es la que es.
            next
        } else if to.as_bytes().get(1) == Some(&b':') {
            resolve(&to, depth + 1)?
        } else {
            return Err(refused("la ruta pasa por un enlace que no se puede seguir"));
        };
    }
    Ok(cur)
}

/// Sujeta una carpeta que existe.
pub(super) fn pin(dir: &str) -> io::Result<Pin> {
    let real = resolve(dir, 0)?;
    // Sin FILE_SHARE_DELETE: Windows no deja mover ni borrar esta carpeta ni las de encima.
    let handle = open(&real, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
    if basic_info(&handle)?.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY && !real.ends_with('\\') {
        // Un disco montado en una carpeta también es un punto de reanálisis: se comprueba abajo.
        let volume = std::fs::read_link(exact(&real)).is_ok_and(|t| t.to_string_lossy().contains("Volume{"));
        if !volume {
            return Err(refused("no es una carpeta normal"));
        }
    }
    let want = long_name(&real).unwrap_or_else(|| real.clone());
    if final_path(&handle)?.to_lowercase() != want.to_lowercase() {
        return Err(refused("la carpeta ha cambiado de sitio mientras se trabajaba en ella"));
    }
    Ok(Pin { _handle: handle, real })
}

/// Sujeta la carpeta de `path` y da su ruta segura.
fn pinned(path: &str) -> io::Result<(Pin, PathBuf)> {
    let (dir, name) = split(path).ok_or(io::ErrorKind::InvalidInput)?;
    let p = pin(dir)?;
    let full = p.child(name);
    Ok((p, full))
}

// ================================================================== Cambios

/// Mueve sin pisar nada y sin cambiar de unidad.
fn move_new(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    let (a, b) = (to_wide(from), to_wide(to));
    // SAFETY: rutas terminadas en NUL.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } == 0 { Err(last_error()) } else { Ok(()) }
}

pub(super) fn rename(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    move_new(&from, &to)
}

pub(super) fn copy_file(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    let (a, b) = (to_wide(&from), to_wide(&to));
    let copy = |flags| {
        // SAFETY: rutas terminadas en NUL; sin función de progreso ni cancelación.
        let ok = unsafe { CopyFileExW(a.as_ptr(), b.as_ptr(), None, std::ptr::null(), std::ptr::null_mut(), flags) };
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    };
    // Un enlace se copia como enlace: nunca se lee lo que tiene detrás, que podría ser algo que
    // solo ven los administradores.
    let flags = COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK;
    // Lo de una app de la Store que vive en otro disco está cifrado, y la clave se va con ella. En el de Windows no lo
    // estaría: su copia tampoco. A lo que haya cifrado el usuario no se le quita.
    let store = store::is_far(&strip_prefix(from.to_string_lossy().into_owned()));
    match copy(flags) {
        Err(e) if store && e.raw_os_error() == Some(ERROR_ENCRYPTION_FAILED as i32) => copy(flags | COPY_FILE_ALLOW_DECRYPTED_DESTINATION)?,
        done => done?,
    }
    settle(&to)
}

/// Un segundo nombre para el mismo archivo (un enlace duro). Falla si no es la misma unidad.
pub(super) fn link_file(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    std::fs::hard_link(from, to)
}

/// Espera a que un archivo recién copiado esté de verdad en el disco: Windows lo tiene unos
/// segundos en la memoria, y después de copiar se borra el original.
fn settle(path: &std::path::Path) -> io::Result<()> {
    let md = std::fs::symlink_metadata(path)?;
    if md.file_type().is_symlink() {
        return Ok(());
    }
    let read_only = md.permissions().readonly();
    let mark = |on: bool| {
        let mut perms = md.permissions();
        perms.set_readonly(on);
        std::fs::set_permissions(path, perms)
    };
    if read_only {
        mark(false)?;
    }
    // Si su carpeta no deja escribir ni a los administradores, no hay más que hacer.
    let done = std::fs::OpenOptions::new().write(true).open(path).map_or(Ok(()), |f| f.sync_all());
    if read_only {
        mark(true)?;
    }
    done
}

pub(super) fn remove_file(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    let Err(e) = std::fs::remove_file(&path) else { return Ok(()) };
    let md = std::fs::symlink_metadata(&path)?;
    if md.file_attributes() & FILE_ATTRIBUTE_READONLY == 0 {
        return Err(e);
    }
    let mut perms = md.permissions();
    #[allow(clippy::permissions_set_readonly_false)] // En Windows solo quita el atributo.
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms)?;
    std::fs::remove_file(&path)
}

pub(super) fn remove_dir(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::remove_dir(path)
}

/// La biblioteca estándar borra carpetas sin seguir enlaces, aunque los pongan a mitad.
pub(super) fn remove_dir_all(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::remove_dir_all(path)
}

/// Crea una carpeta nueva para lo que guarda Raíz: solo entran los administradores y no hereda nada.
pub(super) fn create_dir(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    new_private(&path)
}

/// Crea una carpeta con los permisos que le da la de encima y, además, los suyos: unos de [`permissions`].
pub(super) fn create_dir_as(path: &str, sddl: &str) -> io::Result<()> {
    let sd = Descriptor::new(sddl)?;
    let (_p, path) = pinned(path)?;
    std::fs::create_dir(&path)?;
    let set = || {
        // Si se le dan al crearla, Windows no le suma los de la de encima. Y se le dan a la carpeta
        // abierta, no a la ruta: nadie puede cambiarla por un enlace a medias.
        let h = open(&path.to_string_lossy(), FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC | WRITE_OWNER, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
        if basic_info(&h)?.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY {
            return Err(refused("no es una carpeta normal"));
        }
        let label = sd.label();
        let what = DACL_SECURITY_INFORMATION
            | if sd.alone() { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION }
            | if label.is_null() { 0 } else { LABEL_SECURITY_INFORMATION };
        // SAFETY: carpeta abierta con permiso para cambiarlos; las dos listas viven en `sd`.
        let r = unsafe { SetSecurityInfo(h.0, SE_FILE_OBJECT, what, std::ptr::null_mut(), std::ptr::null_mut(), sd.dacl()?, label) };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) }
    };
    set().inspect_err(|_| drop(std::fs::remove_dir(&path)))
}

pub(super) fn create_dir_all(path: &str) -> io::Result<()> {
    let mut missing: Vec<&str> = Vec::new();
    let mut cur = path;
    loop {
        match std::fs::symlink_metadata(exact(cur)) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let (dir, name) = split(cur).ok_or(e)?;
                missing.push(name);
                cur = dir;
            }
            Err(e) => return Err(e),
        }
    }
    let mut at = pin(cur)?;
    for name in missing.into_iter().rev() {
        match std::fs::create_dir(at.child(name)) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        at = pin(&join(&at.real, name))?;
    }
    Ok(())
}

pub(super) fn write_file(path: &str, data: &[u8]) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::write(path, data)
}

pub(super) fn write_atomic(path: &str, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let (dir, name) = split(path).ok_or(io::ErrorKind::InvalidInput)?;
    let p = pin(dir)?;
    let tmp = p.child(&format!("{name}.tmp"));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    // En el disco antes de sustituir el bueno.
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p.child(name)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Abre (y crea) un archivo sin compartirlo con nadie. Se suelta al cerrar Raíz, también si se
/// cierra de golpe.
pub(super) fn lock(path: &str) -> io::Result<Box<dyn Send>> {
    use std::os::windows::fs::OpenOptionsExt;
    let (_p, path) = pinned(path)?;
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path)?;
    Ok(Box::new(f))
}

// ================================================================== Mirar

/// `true` solo si Windows responde que no existe y nada en el camino es un enlace a algo que no
/// está (un disco externo sin conectar).
pub(super) fn missing(path: &str) -> bool {
    let gone = |e: &io::Error| matches!(e.raw_os_error(), Some(2 | 3));
    match std::fs::symlink_metadata(exact(path)) {
        Err(e) if gone(&e) => {}
        _ => return false,
    }
    let mut cur = path;
    while let Some((dir, _)) = split(cur) {
        if std::fs::metadata(exact(dir)).is_ok() {
            return true;
        }
        match std::fs::symlink_metadata(exact(dir)) {
            Err(e) if gone(&e) => cur = dir,
            _ => return false,
        }
    }
    // Ni siquiera está la unidad.
    false
}

fn file_time(ft: i64) -> Option<SystemTime> {
    const UNIX: i64 = 116_444_736_000_000_000;
    // Segundos y fracción por separado: en nanosegundos no caben las fechas muy lejanas.
    let t = u64::try_from(ft - UNIX).ok().filter(|t| *t > 0)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(t / 10_000_000, (t % 10_000_000) as u32 * 100))
}

fn newest_of(creation: i64, write: i64, change: i64) -> Option<SystemTime> {
    file_time(creation.max(write).max(change))
}

/// Lo más reciente (creado, modificado o movido) de un elemento y de todo lo que tiene dentro.
/// No sigue enlaces. `None` si algo no se pudo leer.
pub(super) fn last_touched(path: &str) -> Option<SystemTime> {
    let info = basic_info(&open(path, FILE_READ_ATTRIBUTES, SHARE_ALL).ok()?).ok()?;
    let mut newest = newest_of(info.CreationTime, info.LastWriteTime, info.ChangeTime)?;
    if info.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY {
        return Some(newest);
    }
    let mut buf = vec![0u64; 8192];
    let mut stack = vec![path.to_string()];
    while let Some(dir) = stack.pop() {
        let h = open(&dir, FILE_LIST_DIRECTORY, SHARE_ALL).ok()?;
        loop {
            // SAFETY: `buf` está alineado a 8 bytes y tiene el tamaño indicado.
            let ok = unsafe { GetFileInformationByHandleEx(h.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32) };
            if ok == 0 {
                if last_error().raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                    break;
                }
                return None;
            }
            let mut at = 0usize;
            loop {
                // SAFETY: Windows deja en `buf` registros seguidos; `NextEntryOffset` lleva al
                // siguiente y el nombre va detrás de cada uno, con su longitud en bytes.
                let (e, name) = unsafe {
                    let e = &*buf.as_ptr().cast::<u8>().add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                    let name = std::slice::from_raw_parts(e.FileName.as_ptr(), e.FileNameLength as usize / 2);
                    (e, String::from_utf16_lossy(name))
                };
                if name != "." && name != ".." {
                    if let Some(t) = newest_of(e.CreationTime, e.LastWriteTime, e.ChangeTime) {
                        newest = newest.max(t);
                    }
                    if e.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == FILE_ATTRIBUTE_DIRECTORY {
                        stack.push(join(&dir, &name));
                    }
                }
                if e.NextEntryOffset == 0 {
                    break;
                }
                at += e.NextEntryOffset as usize;
            }
        }
    }
    Some(newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;
    use windows_sys::Win32::Foundation::ERROR_INVALID_OWNER;

    fn text(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    /// Una carpeta se vuelve a hacer con los permisos que tenía. Los de la de encima los hereda, y los
    /// suyos los hereda lo que tenga dentro.
    #[test]
    fn permisos_de_ida_y_vuelta() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let rules = |d: &str| permissions(d).unwrap_or_else(|| panic!("{d}: {}", io::Error::last_os_error()));
        let dir = format!(r"{root}\app");
        create_dir_as(&dir, "D:AI(A;OICI;FA;;;S-1-15-3-1-2-3-4)S:AI(ML;OICI;NW;;;LW)").unwrap();
        let own = rules(&dir);
        assert!(own.contains("(A;OICI;FA;;;S-1-15-3-1-2-3-4)") && own.contains("(ML;OICI;NW;;;LW)") && own.contains("ID;FA;;;"), "{own}");
        create_dir_all(&format!(r"{dir}\fotos")).unwrap();
        let inside = rules(&format!(r"{dir}\fotos"));
        assert!(inside.contains("(A;OICIID;FA;;;S-1-15-3-1-2-3-4)"), "{inside}");
        // Lo que se guardó de ella vale para hacer otra igual.
        create_dir_as(&format!(r"{root}\otra"), "D:AI(A;OICI;FA;;;S-1-15-3-1-2-3-4)").unwrap();
        assert!(!rules(&format!(r"{root}\otra")).contains("(ML;"));
        // Una que no heredaba nada sigue sin heredarlo.
        create_dir_as(&format!(r"{root}\sola"), "D:PAI(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-15-3-1-2-3-4)").unwrap();
        let alone = rules(&format!(r"{root}\sola"));
        assert!(alone.starts_with("D:P") && !alone.contains("ID;FA;;;"), "{alone}");
        assert!(create_dir_as(&dir, "D:AI(A;;FA;;;WD)").is_err(), "ya existe");
        assert!(create_dir_as(&format!(r"{dir}\mal"), "esto no son permisos").is_err());
        assert_eq!(permissions(&format!(r"{dir}\mal")), None);
    }

    /// Une dos carpetas (`mklink /J`). `false` si aquí no se puede (Wine).
    fn junction(link: &Path, to: &Path) -> bool {
        let ok = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(to).output().is_ok_and(|o| o.status.success());
        ok && std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink())
    }

    /// Lo que guarda Raíz conserva los permisos que heredaba de su sitio. Lo que los perdió en la carpeta de
    /// una versión anterior los recupera al volver.
    #[test]
    fn lo_guardado_conserva_sus_permisos() {
        let icacls = |path: &str, how: &[&str]| assert!(Command::new("icacls").arg(path).args(how).output().unwrap().status.success(), "{path}");
        let all = |base: &str| ["", r"\datos", r"\datos\a.txt"].map(|r| text_of(&format!("{base}{r}"), DACL_SECURITY_INFORMATION).unwrap());
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let store = format!(r"{root}\Raiz");
        // Los permisos de la carpeta de Raíz solo los puede poner un administrador.
        if new_private(&exact(&store)).is_err_and(|e| e.raw_os_error() == Some(ERROR_INVALID_OWNER as i32)) {
            return;
        }
        assert!(is_private(&store) && create_private_dir(&store).is_ok() && is_private(&store));
        // Como «Archivos de programa»: lo de dentro hereda que los usuarios lo pueden abrir.
        let (place, docs) = (format!(r"{root}\programas"), format!(r"{root}\documentos"));
        for dir in [&place, &docs] {
            std::fs::create_dir(dir).unwrap();
            icacls(dir, &["/inheritance:r", "/grant", "*S-1-5-32-544:(OI)(CI)F", "/grant", "*S-1-5-32-545:(OI)(CI)RX"]);
        }
        let game = format!(r"{place}\juego");
        for dir in [&game, &docs] {
            std::fs::create_dir_all(format!(r"{dir}\datos")).unwrap();
            std::fs::write(format!(r"{dir}\datos\a.txt"), "a").unwrap();
            // Y con algo suyo propio.
            icacls(&format!(r"{dir}\datos"), &["/grant", "*S-1-5-32-546:(OI)(CI)R"]);
        }
        let linked = junction(Path::new(&format!(r"{game}\enlace")), Path::new(&docs));
        let (before, before_docs) = (all(&game), all(&docs));
        // Alguien entra en la carpeta de Raíz con «Continuar» y Raíz la vuelve a cerrar.
        let open_and_close = || {
            icacls(&store, &["/grant", "*S-1-5-32-546:(OI)(CI)R"]);
            assert!(!is_private(&store));
            create_private_dir(&store).unwrap();
            assert!(is_private(&store));
        };
        let new = format!(r"{store}\nueva");
        create_dir(&new).unwrap();
        assert!(is_private(&new) && create_dir(&new).is_err());
        // Una red: otro nombre de un archivo que sigue en su sitio.
        link_file(&format!(r"{game}\datos\a.txt"), &format!(r"{new}\2")).unwrap();
        open_and_close();
        assert_eq!(all(&game), before);
        rename(&game, &format!(r"{new}\1")).unwrap();
        open_and_close();
        rename(&format!(r"{new}\1"), &game).unwrap();
        assert_eq!(all(&game), before);
        let old = format!(r"{store}\vieja");
        std::fs::create_dir(&old).unwrap();
        assert!(!is_private(&old));
        rename(&game, &format!(r"{old}\1")).unwrap();
        open_and_close();
        rename(&format!(r"{old}\1"), &game).unwrap();
        assert_ne!(all(&game), before, "aquí es donde se pierden");
        inherit_again(&game).unwrap();
        assert_eq!(all(&game), before);
        // A lo que lleva un enlace no le pasa nada.
        if linked {
            inherit_again(&format!(r"{game}\enlace")).unwrap();
        }
        assert_eq!(all(&docs), before_docs);
    }

    #[test]
    fn separa_carpeta_y_nombre() {
        assert_eq!(split(r"C:\a\b"), Some((r"C:\a", "b")));
        assert_eq!(split(r"C:\a\"), Some((r"C:\", "a")));
        assert_eq!(split(r"C:\"), None);
        assert_eq!(exact(r"C:\a."), PathBuf::from(r"\\?\C:\a."));
        assert_eq!(exact(r"\\servidor\x"), PathBuf::from(r"\\?\UNC\servidor\x"));
    }

    #[test]
    fn cambios_normales() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        create_dir_all(&format!(r"{root}\a\b\c")).unwrap();
        write_atomic(&format!(r"{root}\a\b\c\uno.txt"), b"1").unwrap();
        write_atomic(&format!(r"{root}\a\b\c\uno.txt"), b"2").unwrap();
        assert_eq!(std::fs::read(format!(r"{root}\a\b\c\uno.txt")).unwrap(), b"2");
        assert!(!Path::new(&format!(r"{root}\a\b\c\uno.txt.tmp")).exists());
        let (uno, dos) = (format!(r"{root}\a\b\c\uno.txt"), format!(r"{root}\a\dos.txt"));
        let read_only = |f: &str, on: bool| {
            let mut perms = std::fs::metadata(f).unwrap().permissions();
            perms.set_readonly(on);
            std::fs::set_permissions(f, perms).unwrap();
        };
        // Asegurar la copia en el disco no le cambia ni la fecha ni el «solo lectura».
        read_only(&uno, true);
        copy_file(&uno, &dos).unwrap();
        let (a, b) = (std::fs::metadata(&uno).unwrap(), std::fs::metadata(&dos).unwrap());
        assert!(b.permissions().readonly() && a.file_attributes() == b.file_attributes() && a.modified().unwrap() == b.modified().unwrap());
        read_only(&uno, false);
        read_only(&dos, false);
        assert!(copy_file(&format!(r"{root}\a\b\c\uno.txt"), &format!(r"{root}\a\dos.txt")).is_err());
        rename(&format!(r"{root}\a\b"), &format!(r"{root}\z")).unwrap();
        assert!(rename(&format!(r"{root}\a\dos.txt"), &format!(r"{root}\z\c\uno.txt")).is_err());
        read_only(&dos, true);
        remove_file(&dos).unwrap();
        remove_dir(&format!(r"{root}\a")).unwrap();
        remove_dir_all(&format!(r"{root}\z")).unwrap();
        assert!(create_dir(&root).is_err());
        assert!(rename(r"\\servidor\x\y", &root).is_err());
    }

    #[test]
    fn no_sigue_enlaces_de_otros() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let (real, link) = (format!(r"{root}\importante"), format!(r"{root}\enlace"));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(format!(r"{real}\no-tocar.txt"), "x").unwrap();
        if !junction(Path::new(&link), Path::new(&real)) {
            return;
        }
        // Quitar el enlace no toca lo que hay detrás.
        let victim = format!(r"{link}\no-tocar.txt");
        if !owned_by_admin(&link) {
            assert!(remove_file(&victim).is_err());
            assert!(rename(&victim, &format!(r"{root}\robado.txt")).is_err());
            assert!(write_file(&format!(r"{link}\nuevo.txt"), b"x").is_err());
            assert!(create_dir_all(&format!(r"{link}\a\b")).is_err());
        }
        remove_dir_all(&link).unwrap();
        assert!(Path::new(&format!(r"{real}\no-tocar.txt")).exists());
    }

    /// Los de las apps de la Store que viven en otro disco, que son de la cuenta del usuario, sí. Pero solo si llevan a
    /// la misma carpeta de allí y sin pasar por otro.
    #[test]
    fn sigue_los_enlaces_de_la_store() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        // Esa carpeta va en la raíz de un disco.
        let far = format!(r"C:\WpSystem\raiz-prueba-{}", std::process::id());
        let app = |name: &str| format!(r"AppData\Local\Packages\{name}");
        let me = format!("*{}", crate::sys::session::user_sid().unwrap());
        let link = |at: &str, to: &str| {
            std::fs::create_dir_all(Path::new(at).parent().unwrap()).unwrap();
            let ok = junction(Path::new(at), Path::new(to));
            // Lo que hace un administrador es de los administradores.
            ok && Command::new("icacls").args([at, "/setowner", &me, "/L"]).output().is_ok_and(|o| o.status.success()) && !owned_by_admin(at)
        };
        let notes = format!(r"{far}\{}\LocalState", app("Notas_abc"));
        std::fs::create_dir_all(&notes).unwrap();
        let secret = format!(r"{root}\importante");
        std::fs::create_dir_all(format!(r"{secret}\LocalState")).unwrap();
        let (good, wrong, crooked) = (format!(r"{root}\{}\LocalState", app("Notas_abc")), format!(r"{root}\{}\RoamingState", app("Notas_abc")), format!(r"{root}\{}\LocalState", app("Otra_abc")));
        let middle = format!(r"{far}\{}", app("Otra_abc"));
        if link(&good, &notes) && link(&wrong, &notes) && link(&middle, &secret) && link(&crooked, &format!(r"{middle}\LocalState")) {
            create_dir_all(&format!(r"{good}\notas")).unwrap();
            write_file(&format!(r"{good}\notas\a.txt"), b"x").unwrap();
            assert!(Path::new(&format!(r"{notes}\notas\a.txt")).exists());
            copy_file(&format!(r"{good}\notas\a.txt"), &format!(r"{root}\copia.txt")).unwrap();
            rename(&format!(r"{good}\notas\a.txt"), &format!(r"{good}\b.txt")).unwrap();
            assert!(Path::new(&format!(r"{notes}\b.txt")).exists());
            for bad in [&wrong, &crooked] {
                assert!(write_file(&format!(r"{bad}\c.txt"), b"x").is_err(), "{bad}");
            }
            // Sin lo de detrás (un disco quitado) se sigue sabiendo a dónde llevaba.
            std::fs::remove_dir_all(&notes).unwrap();
            assert_eq!(crate::platform::FileSystem::real_path(&crate::sys::windows::WinFs, &good).map(|r| r.to_lowercase()), Some(notes.to_lowercase()));
        } else {
            assert!(std::env::var_os("GITHUB_ACTIONS").is_none(), "en GitHub se tiene que poder probar");
        }
        // Con los enlaces dentro: se quitan, sin seguirlos.
        std::fs::remove_dir_all(&far).unwrap();
        let _ = std::fs::remove_dir(r"C:\WpSystem");
        assert!(Path::new(&format!(r"{secret}\LocalState")).exists());
    }

    #[test]
    fn sujeta_la_carpeta() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let dir = format!(r"{root}\a\b");
        std::fs::create_dir_all(&dir).unwrap();
        let p = pin(&dir).unwrap();
        assert!(std::fs::rename(&dir, format!(r"{root}\a\c")).is_err());
        drop(p);
        std::fs::rename(&dir, format!(r"{root}\a\c")).unwrap();
    }

    #[test]
    fn falta_de_verdad() {
        let t = tempfile::tempdir().unwrap();
        let root = text(t.path());
        assert!(missing(&format!(r"{root}\nada\de\nada.exe")));
        assert!(!missing(&root));
        // Una unidad que no está: no se sabe.
        let free = (b'E'..=b'Y').rev().map(|c| format!(r"{}:\", c as char)).find(|d| std::fs::metadata(d).is_err()).unwrap();
        assert!(!missing(&format!(r"{free}Juegos\x.exe")));
        // Un enlace a una carpeta que ya no está: tampoco.
        let (real, link) = (t.path().join("fuera"), t.path().join("enlace"));
        std::fs::create_dir(&real).unwrap();
        if junction(&link, &real) {
            std::fs::remove_dir(&real).unwrap();
            assert!(!missing(&format!(r"{}\x.exe", text(&link))));
        }
    }

    #[test]
    fn lo_copiado_es_reciente() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("a").join("b");
        std::fs::create_dir_all(&dir).unwrap();
        let f = std::fs::File::create(dir.join("viejo.dat")).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(86_400 * 900)).unwrap();
        drop(f);
        let newest = last_touched(&text(&t.path().join("a"))).unwrap();
        assert!(newest.elapsed().unwrap_or_default() < Duration::from_secs(600));
        assert_eq!(last_touched(&text(&t.path().join("no-esta"))), None);
    }

    #[test]
    fn un_solo_dueno_del_candado() {
        let t = tempfile::tempdir().unwrap();
        let path = format!(r"{}\raiz.lock", long_name(&text(t.path())).unwrap());
        let a = lock(&path).unwrap();
        assert!(lock(&path).is_err());
        drop(a);
        assert!(lock(&path).is_ok());
    }
}
