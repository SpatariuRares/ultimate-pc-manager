//! The real [`TaskReader`]: Task Scheduler 2.0 through its COM interface
//! (`ITaskService`), called through the interfaces' vtables as the GPU
//! reader does with DXGI. Every call happens with COM joined for the call
//! and every object released before it is left. The slots are those of
//! `taskschd.h` (IUnknown 0-2, IDispatch 3-6, then each interface's own
//! methods in order).

use super::{Listing, RawTask, Refusal, TaskReader};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::core::{BSTR, GUID, HRESULT};
use windows_sys::Win32::Foundation::{SysAllocString, SysFreeString, SysStringLen, E_ACCESSDENIED};
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

const CLSID_TASK_SCHEDULER: GUID = GUID::from_u128(0x0f87369f_a4e5_4cfc_bd3e_73e6154572dd);
const IID_ITASK_SERVICE: GUID = GUID::from_u128(0x2faba4c7_4da9_4013_9697_20cc3fd40f85);
const IID_IEXEC_ACTION: GUID = GUID::from_u128(0x4c3d624d_fd6b_49a3_b9b7_09cb3cd3f047);
/// `GetTasks` flag: list hidden tasks too.
const TASK_ENUM_HIDDEN: i32 = 1;
/// `IAction::get_Type` of an action that starts a program.
const TASK_ACTION_EXEC: i32 = 0;
const VT_I4: u16 = 3;

// Vtable slots.
const RELEASE: usize = 2;
const QUERY_INTERFACE: usize = 0;
// ITaskService
const SERVICE_GET_FOLDER: usize = 7;
const SERVICE_CONNECT: usize = 10;
// ITaskFolder
const FOLDER_GET_FOLDERS: usize = 10;
const FOLDER_GET_TASK: usize = 13;
const FOLDER_GET_TASKS: usize = 14;
// Collections (ITaskFolderCollection, IRegisteredTaskCollection,
// ITriggerCollection, IActionCollection)
const COLLECTION_COUNT: usize = 7;
const COLLECTION_ITEM: usize = 8;
// IRegisteredTask
const TASK_PATH: usize = 8;
const TASK_GET_ENABLED: usize = 10;
const TASK_PUT_ENABLED: usize = 11;
const TASK_RUN: usize = 12;
const TASK_LAST_RUN: usize = 15;
const TASK_LAST_RESULT: usize = 16;
const TASK_NEXT_RUN: usize = 18;
const TASK_DEFINITION: usize = 19;
// ITaskDefinition
const DEFINITION_TRIGGERS: usize = 9;
const DEFINITION_ACTIONS: usize = 17;
// ITrigger, IAction
const TRIGGER_TYPE: usize = 7;
const ACTION_TYPE: usize = 9;
// IExecAction
const EXEC_PATH: usize = 10;
const EXEC_ARGUMENTS: usize = 12;

/// Task Scheduler on this machine, read and changed with the user's rights.
pub struct ComReader;

impl TaskReader for ComReader {
    fn list(&self) -> Result<Listing, String> {
        with_com(|| {
            let root = root().map_err(|hr| crate::i18n::tf("startup.scheduled.errors.taskSchedulerUnreadable", &[("error", &hr_text(hr))]))?;
            let mut listing = Listing::default();
            read_folder(&root, &mut listing);
            Ok(listing)
        })
    }

    fn set_enabled(&self, path: &str, enable: bool) -> Result<(), Refusal> {
        with_com(|| {
            let task = task_at(path)?;
            // SAFETY: slot 11 of IRegisteredTask is put_Enabled(VARIANT_BOOL).
            let hr = unsafe {
                let f: unsafe extern "system" fn(*mut c_void, i16) -> HRESULT = std::mem::transmute(task.slot(TASK_PUT_ENABLED));
                f(task.0, if enable { -1 } else { 0 })
            };
            refused(hr)
        })
    }

    fn run(&self, path: &str) -> Result<(), Refusal> {
        with_com(|| {
            let task = task_at(path)?;
            let mut running = null_mut();
            // SAFETY: slot 12 of IRegisteredTask is Run(VARIANT, IRunningTask**).
            let hr = unsafe {
                let f: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut c_void) -> HRESULT = std::mem::transmute(task.slot(TASK_RUN));
                f(task.0, Variant::empty(), &mut running)
            };
            drop(Obj(running));
            refused(hr)
        })
    }
}

/// Runs `f` with COM joined on this thread; leaves it only if this call
/// joined it (a thread already in another apartment keeps its own).
fn with_com<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: balanced with CoUninitialize below when it succeeded.
    let joined = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) } >= 0;
    let out = f();
    if joined {
        // SAFETY: every COM object `f` made is dropped by now.
        unsafe { CoUninitialize() };
    }
    out
}

/// The root task folder of this machine's Task Scheduler.
fn root() -> Result<Obj, HRESULT> {
    let mut service = null_mut();
    // SAFETY: a plain in-process instance of the Task Scheduler class.
    let hr = unsafe { CoCreateInstance(&CLSID_TASK_SCHEDULER, null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASK_SERVICE, &mut service) };
    let service = Obj(service);
    if hr < 0 || service.0.is_null() {
        return Err(hr);
    }
    // SAFETY: slot 10 of ITaskService is Connect(VARIANT x4): all empty,
    // this machine as this user.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, Variant, Variant, Variant, Variant) -> HRESULT = std::mem::transmute(service.slot(SERVICE_CONNECT));
        f(service.0, Variant::empty(), Variant::empty(), Variant::empty(), Variant::empty())
    };
    if hr < 0 {
        return Err(hr);
    }
    let root = Bstr::new("\\");
    service.obj_with(SERVICE_GET_FOLDER, root.0)
}

/// The registered task at `path`.
fn task_at(path: &str) -> Result<Obj, Refusal> {
    let root = root().map_err(refusal)?;
    let path = Bstr::new(path);
    root.obj_with(FOLDER_GET_TASK, path.0).map_err(refusal)
}

fn refused(hr: HRESULT) -> Result<(), Refusal> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(refusal(hr))
    }
}

fn refusal(hr: HRESULT) -> Refusal {
    if hr == E_ACCESSDENIED {
        Refusal::Denied
    } else {
        Refusal::Failed(hr_text(hr))
    }
}

/// What a failure code says: Windows' own text for a Win32 error, the code
/// otherwise.
fn hr_text(hr: HRESULT) -> String {
    let code = hr as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        std::io::Error::from_raw_os_error((code & 0xFFFF) as i32).to_string()
    } else {
        crate::i18n::tf("startup.scheduled.errors.taskSchedulerSaid", &[("code", &format!("0x{code:08X}"))])
    }
}

/// The tasks of `folder` and of every folder under it. A task that cannot
/// be read is counted as not shown; a folder that cannot be read lists
/// nothing.
fn read_folder(folder: &Obj, listing: &mut Listing) {
    if let Ok(tasks) = folder.obj_with_long(FOLDER_GET_TASKS, TASK_ENUM_HIDDEN) {
        for i in 1..=tasks.long(COLLECTION_COUNT).unwrap_or(0) {
            match tasks.obj_with_variant(COLLECTION_ITEM, Variant::long(i)).ok().and_then(|t| read_task(&t)) {
                Some(task) => listing.tasks.push(task),
                None => listing.not_shown += 1,
            }
        }
    }
    if let Ok(folders) = folder.obj_with_long(FOLDER_GET_FOLDERS, 0) {
        for i in 1..=folders.long(COLLECTION_COUNT).unwrap_or(0) {
            if let Ok(sub) = folders.obj_with_variant(COLLECTION_ITEM, Variant::long(i)) {
                read_folder(&sub, listing);
            }
        }
    }
}

/// One registered task; `None` when even its path cannot be read.
fn read_task(task: &Obj) -> Option<RawTask> {
    let mut raw = RawTask {
        path: task.bstr(TASK_PATH).ok()?,
        enabled: task.short(TASK_GET_ENABLED).is_ok_and(|b| b != 0),
        last_run: task.double(TASK_LAST_RUN).unwrap_or(0.0),
        next_run: task.double(TASK_NEXT_RUN).unwrap_or(0.0),
        last_result: task.long(TASK_LAST_RESULT).ok(),
        ..Default::default()
    };
    if let Ok(definition) = task.obj(TASK_DEFINITION) {
        if let Ok(triggers) = definition.obj(DEFINITION_TRIGGERS) {
            for i in 1..=triggers.long(COLLECTION_COUNT).unwrap_or(0) {
                if let Some(kind) = triggers.obj_with_long(COLLECTION_ITEM, i).ok().and_then(|t| t.long(TRIGGER_TYPE).ok()) {
                    raw.triggers.push(kind);
                }
            }
        }
        if let Ok(actions) = definition.obj(DEFINITION_ACTIONS) {
            for i in 1..=actions.long(COLLECTION_COUNT).unwrap_or(0) {
                let Ok(action) = actions.obj_with_long(COLLECTION_ITEM, i) else { continue };
                if action.long(ACTION_TYPE) != Ok(TASK_ACTION_EXEC) {
                    continue;
                }
                if let Ok(exec) = action.query(&IID_IEXEC_ACTION) {
                    raw.program = exec.bstr(EXEC_PATH).unwrap_or_default();
                    raw.arguments = exec.bstr(EXEC_ARGUMENTS).unwrap_or_default();
                    break;
                }
            }
        }
    }
    Some(raw)
}

/// A VARIANT passed by value: empty, or a 4-byte integer (`VT_I4`). Laid
/// out as the system's: the type, three reserved words, then the value
/// (two pointers wide).
#[repr(C)]
struct Variant {
    vt: u16,
    reserved: [u16; 3],
    data: [usize; 2],
}

impl Variant {
    fn empty() -> Self {
        Variant { vt: 0, reserved: [0; 3], data: [0; 2] }
    }

    fn long(value: i32) -> Self {
        Variant { vt: VT_I4, reserved: [0; 3], data: [value as u32 as usize, 0] }
    }
}

/// A BSTR this code allocated, freed when dropped.
struct Bstr(BSTR);

impl Bstr {
    fn new(text: &str) -> Self {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is nul-terminated; the copy is owned by this value.
        Bstr(unsafe { SysAllocString(wide.as_ptr()) })
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        // SAFETY: allocated by SysAllocString (or a COM out-parameter), freed once.
        unsafe { SysFreeString(self.0) };
    }
}

/// A COM interface pointer this code owns, released when dropped.
struct Obj(*mut c_void);

impl Drop for Obj {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: slot 2 of every interface is IUnknown::Release.
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.slot(RELEASE));
                f(self.0);
            }
        }
    }
}

impl Obj {
    /// The function at vtable slot `index`.
    ///
    /// # Safety
    /// `self.0` is a live interface whose vtable has that slot.
    unsafe fn slot(&self, index: usize) -> *const c_void {
        let vtable = *(self.0 as *const *const *const c_void);
        *vtable.add(index)
    }

    /// Calls a `get_X(Out**)`-shaped method (one out-parameter, no input).
    fn out<T: Default>(&self, index: usize) -> Result<T, HRESULT> {
        let mut value = T::default();
        // SAFETY: the caller names a slot of that shape for this interface.
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut T) -> HRESULT = std::mem::transmute(self.slot(index));
            f(self.0, &mut value)
        };
        if hr < 0 {
            Err(hr)
        } else {
            Ok(value)
        }
    }

    fn long(&self, index: usize) -> Result<i32, HRESULT> {
        self.out::<i32>(index)
    }

    fn short(&self, index: usize) -> Result<i16, HRESULT> {
        self.out::<i16>(index)
    }

    fn double(&self, index: usize) -> Result<f64, HRESULT> {
        self.out::<f64>(index)
    }

    fn bstr(&self, index: usize) -> Result<String, HRESULT> {
        let raw = self.out::<usize>(index)? as BSTR;
        let owned = Bstr(raw);
        if owned.0.is_null() {
            return Ok(String::new());
        }
        // SAFETY: a BSTR holds SysStringLen UTF-16 units.
        let units = unsafe { std::slice::from_raw_parts(owned.0, SysStringLen(owned.0) as usize) };
        Ok(String::from_utf16_lossy(units))
    }

    fn obj(&self, index: usize) -> Result<Obj, HRESULT> {
        self.out::<usize>(index).and_then(|p| non_null(p as *mut c_void))
    }

    /// Calls `Method(In, Out**)` for an input passed in one register or
    /// slot (a BSTR or a LONG); `A` is its type.
    fn obj_in<A>(&self, index: usize, arg: A) -> Result<Obj, HRESULT> {
        let mut out = null_mut();
        // SAFETY: the caller names a slot of that shape for this interface.
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, A, *mut *mut c_void) -> HRESULT = std::mem::transmute(self.slot(index));
            f(self.0, arg, &mut out)
        };
        if hr < 0 {
            drop(Obj(out));
            Err(hr)
        } else {
            non_null(out)
        }
    }

    fn obj_with(&self, index: usize, arg: BSTR) -> Result<Obj, HRESULT> {
        self.obj_in(index, arg)
    }

    fn obj_with_long(&self, index: usize, arg: i32) -> Result<Obj, HRESULT> {
        self.obj_in(index, arg)
    }

    fn obj_with_variant(&self, index: usize, arg: Variant) -> Result<Obj, HRESULT> {
        self.obj_in(index, arg)
    }

    /// The interface `iid` of this object.
    fn query(&self, iid: &GUID) -> Result<Obj, HRESULT> {
        self.obj_in(QUERY_INTERFACE, iid as *const GUID)
    }
}

fn non_null(p: *mut c_void) -> Result<Obj, HRESULT> {
    if p.is_null() {
        // E_POINTER: the call said it succeeded but gave nothing.
        Err(0x8000_4003_u32 as HRESULT)
    } else {
        Ok(Obj(p))
    }
}
