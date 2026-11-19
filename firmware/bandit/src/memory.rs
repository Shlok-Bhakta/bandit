//! Where the heap goes, for the log: free and largest block, NimBLE's buffer pools and every
//! task's unused stack. The pools and stacks are what the sizes in sdkconfig.defaults and the
//! threads' `stack_size`s were cut to, so their slack is logged now and then.

use esp_idf_svc::sys;

/// `memory: largest free block …, lowest free since boot …, free now …`.
pub fn summary() -> String {
    let (largest, lowest, free) = unsafe {
        (sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT),
         sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_8BIT),
         sys::heap_caps_get_free_size(sys::MALLOC_CAP_8BIT))
    };
    format!("largest free block {largest} B, lowest free since boot {lowest} B, free now {free} B")
}

/// Runs `f` with the main heap region's largest free block taken but `leave` bytes, so what it
/// allocates beyond those lands in the smaller regions (21 KB of RAM, 32 KB of DRAM, RTC RAM) the
/// allocator otherwise only falls back to, and the main region keeps one bigger block. For what's
/// allocated once at boot and kept. `watch_lowest` then starts the lowest-free mark afresh.
pub fn in_spare_regions<T>(leave: usize, f: impl FnOnce() -> T) -> T {
    // SAFETY: heap_caps calls only; the plug is never read or written, and freed below (freeing
    // null, if it couldn't be taken, does nothing).
    let plug = unsafe {
        let size = sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_8BIT).saturating_sub(leave);
        sys::heap_caps_malloc(size, sys::MALLOC_CAP_8BIT)
    };
    let result = f();
    // SAFETY: `plug` came from heap_caps_malloc above and is freed once.
    unsafe { sys::heap_caps_free(plug) };
    result
}

/// The lowest-free mark from now on, not from the moment a plug (`in_spare_regions`) took the
/// main region.
pub fn watch_lowest() {
    // SAFETY: no arguments; it fails harmlessly if already watching.
    let _ = unsafe { sys::heap_caps_monitor_local_minimum_free_size_start() };
}

/// Free heap now, for marking what each step of starting up took.
pub fn free() -> usize { unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_8BIT) } }

/// Each mempool (NimBLE's and the L2CAP channel's): `name blocks×size min free`.
pub fn pools() -> String {
    let mut parts = Vec::new();
    let mut pool: *mut sys::os_mempool = std::ptr::null_mut();
    loop {
        let mut info: sys::os_mempool_info = Default::default();
        pool = unsafe { sys::os_mempool_info_get_next(pool, &mut info) };
        if pool.is_null() { break; }
        let name = unsafe { std::ffi::CStr::from_ptr(info.omi_name.as_ptr()) }.to_string_lossy().into_owned();
        parts.push(format!("{name} {}x{} min free {}", info.omi_num_blocks, info.omi_block_size, info.omi_min_free));
    }
    parts.join(", ")
}

/// Every task's stack never used so far, in bytes: `name hwm`.
pub fn stacks() -> String {
    let count = unsafe { sys::uxTaskGetNumberOfTasks() } as usize;
    let mut tasks: Vec<sys::TaskStatus_t> = Vec::with_capacity(count + 2);
    let filled = unsafe { sys::uxTaskGetSystemState(tasks.as_mut_ptr(), tasks.capacity() as _, std::ptr::null_mut()) } as usize;
    unsafe { tasks.set_len(filled) };
    tasks.sort_by_key(|task| task.xTaskNumber);
    tasks.iter().map(|task| {
        let name = unsafe { std::ffi::CStr::from_ptr(task.pcTaskName) }.to_string_lossy();
        format!("{name}#{} {}", task.xTaskNumber, task.usStackHighWaterMark)
    }).collect::<Vec<_>>().join(", ")
}

/// This task's stack never used so far, in bytes.
pub fn own_stack_unused() -> u32 { unsafe { sys::uxTaskGetStackHighWaterMark2(std::ptr::null_mut()) } }

/// A thread whose task is called `name` (they're all "pthread" otherwise, so `stacks` couldn't
/// tell them apart), with `stack` bytes of stack.
pub fn spawn<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(name: &'static std::ffi::CStr, stack: usize, f: F)
                                                                 -> std::io::Result<std::thread::JoinHandle<T>> {
    spawn_with(name, stack, None, f)
}

/// `spawn` at `priority` (1-24), not the default.
pub fn spawn_with<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(name: &'static std::ffi::CStr, stack: usize, priority: Option<u8>, f: F)
                                                                      -> std::io::Result<std::thread::JoinHandle<T>> {
    use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
    let default = ThreadSpawnConfiguration::default();
    let priority = priority.unwrap_or(default.priority);
    let _ = ThreadSpawnConfiguration { name: Some(name), stack_size: stack, priority, ..default }.set();
    let spawned = std::thread::Builder::new().stack_size(stack).spawn(f);
    let _ = ThreadSpawnConfiguration::default().set();
    spawned
}

/// Runs `f` once on a FreeRTOS task of its own, with `stack` bytes, at `priority` (1-24): for what
/// starts over and over (commands, swipe decoding). A std thread keeps ~170 B of the heap after it
/// ends (its handle and parker: Rust's thread-exit cleanup never runs on ESP-IDF; `memory
/// threads`), these nothing; but they aren't std threads, so `f` mustn't park or ask for
/// `thread::current()` (blocking on a channel does). False if it couldn't start.
pub fn spawn_task<F: FnOnce() + Send + 'static>(name: &'static std::ffi::CStr, stack: usize, priority: u8, f: F) -> bool {
    unsafe extern "C" fn start<F: FnOnce()>(arg: *mut std::ffi::c_void) {
        // SAFETY: `arg` is the Box `spawn_task` leaked for this task, taken back once.
        let f = unsafe { Box::from_raw(arg as *mut F) };
        f();
        unsafe { sys::vTaskDelete(std::ptr::null_mut()) };
    }
    let arg = Box::into_raw(Box::new(f));
    // SAFETY: the task takes `arg` back (or it's taken back here if there's no task).
    let created = unsafe {
        sys::xTaskCreatePinnedToCore(Some(start::<F>), name.as_ptr(), stack as u32, arg as *mut std::ffi::c_void, priority.into(),
                                     std::ptr::null_mut(), NO_AFFINITY)
    } == 1;
    if !created { drop(unsafe { Box::from_raw(arg) }); }
    created
}

/// `tskNO_AFFINITY`: either core.
const NO_AFFINITY: i32 = 0x7FFF_FFFF;

/// Runs `f` on a task of its own with `stack` bytes and waits for it: for deep work the calling
/// task shouldn't keep stack for all the time (swipe decoding's ~11 KB on the band's task). None
/// if the task couldn't be made (no block that big free).
pub fn run_on<T: Send, F: FnOnce() -> T + Send>(name: &'static std::ffi::CStr, stack: usize, priority: u8, f: F) -> Option<T> {
    let (mut f, mut result) = (Some(f), None);
    run_job(name, stack, priority, &mut || result = f.take().map(|f| f())).then_some(())?;
    result
}

/// `run_on`'s task, not generic (one copy of it): `job` runs there, and a semaphore says it's done.
fn run_job(name: &'static std::ffi::CStr, stack: usize, priority: u8, job: &mut (dyn FnMut() + Send)) -> bool {
    struct Job { job: *mut std::ffi::c_void, done: sys::QueueHandle_t }
    unsafe extern "C" fn start(arg: *mut std::ffi::c_void) {
        // SAFETY: `arg` is the `Job` on `run_job`'s stack, which waits for the semaphore; nothing
        // of it is touched after the give.
        unsafe {
            let job = &*(arg as *const Job);
            (*(job.job as *mut &mut (dyn FnMut() + Send)))();
            sys::xQueueGenericSend(job.done, std::ptr::null(), 0, 0);
            sys::vTaskDelete(std::ptr::null_mut());
        }
    }
    // A binary semaphore (queueQUEUE_TYPE_BINARY_SEMAPHORE), not this task's notification: the
    // band's executor waits on that.
    let done = unsafe { sys::xQueueGenericCreate(1, 0, 3) };
    if done.is_null() { return false; }
    let mut job = job;
    let job = Job { job: &mut job as *mut &mut (dyn FnMut() + Send) as *mut std::ffi::c_void, done };
    // SAFETY: `job` outlives the task's use of it (the take below waits for its give).
    let created = unsafe {
        sys::xTaskCreatePinnedToCore(Some(start), name.as_ptr(), stack as u32, &job as *const Job as *mut std::ffi::c_void,
                                     priority.into(), std::ptr::null_mut(), NO_AFFINITY)
    } == 1;
    if created { unsafe { sys::xQueueSemaphoreTake(done, u32::MAX) }; }
    unsafe { sys::vQueueDelete(done) };
    created
}

/// This task's stack left below the caller, in bytes: how deep the task runs here.
pub fn stack_left() -> usize {
    let here = 0u8;
    let start = unsafe { sys::pxTaskGetStackStart(std::ptr::null_mut()) } as usize;
    (std::ptr::addr_of!(here) as usize).saturating_sub(start)
}

/// PROBE: the heap each way of running something on a thread of its own keeps afterwards.
pub fn thread_test(n: u32) {
    let settle = || std::thread::sleep(std::time::Duration::from_millis(300));
    settle();
    let before = free();
    for _ in 0..n { let _ = spawn(c"t-spawn", 3072, || {}); settle(); }
    let spawned = free();
    for _ in 0..n { let _ = run_on(c"t-run", 3072, 1, || 1); settle(); }
    let tasks = free();
    for _ in 0..n { let _ = std::thread::scope(|s| s.spawn(|| 1).join()); settle(); }
    let ran = free();
    for _ in 0..n { let _ = spawn(c"t-join", 3072, || {}).map(|t| t.join()); settle(); }
    let joined = free();
    log::info!("PROBE: threads {n}: detached {} B, run_on (tasks) {} B, scoped {} B, joined {} B", before as isize - spawned as isize,
               spawned as isize - tasks as isize, tasks as isize - ran as isize, ran as isize - joined as isize);
}

/// Each heap region's free bytes and largest block, on the console (`memory regions`).
pub fn print_regions() { unsafe { sys::heap_caps_print_heap_info(sys::MALLOC_CAP_8BIT) } }
