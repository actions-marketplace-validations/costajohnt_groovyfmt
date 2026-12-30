//! Counts what the tree-sitter runtime allocates, the one measure of its work that shows from
//! outside. Its progress callback only counts steps, and a step takes from nanoseconds to
//! seconds once a file has syntax errors.

use std::cell::Cell;
use std::ffi::c_void;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn realloc(old: *mut c_void, size: usize) -> *mut c_void;
    fn free(old: *mut c_void);
}

thread_local! {
    static LISTS: Cell<usize> = const { Cell::new(0) };
    static NODES: Cell<usize> = const { Cell::new(0) };
    static ERRORS: Cell<usize> = const { Cell::new(0) };
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

/// The lists this thread's parser has copied or made longer since `reset`, which it does once
/// or twice for each node it makes after a syntax error, and seldom before one.
pub fn lists() -> usize {
    LISTS.get()
}

/// The nodes added to the parser's stack since `reset`.
pub fn nodes() -> usize {
    NODES.get()
}

/// At each syntax error since `reset`, what is left open there: `nodes`, and a twenty-fifth of
/// the errors by then, as going back over one of those takes less time. All added up.
pub fn open() -> usize {
    OPEN.get()
}

/// Starts a new count, on a thread whose one parser isn't in the middle of a parse.
pub fn reset() {
    LISTS.set(0);
    NODES.set(NODES.get().min(KEPT_NODES));
    ERRORS.set(0);
    OPEN.set(0);
}

/// The sizes of two of the runtime's structs on a 64-bit machine, by which their allocations
/// are told from others: a node of the parser's stack (`StackNode` in stack.c), and the summary
/// of the stack made at each syntax error (`StackSummary`). Elsewhere, or if another version of
/// the runtime changes them, `open` stays too low and only `lists` is right; the test in
/// lib.rs fails then.
const STACK_NODE: usize = 232;
const STACK_SUMMARY: usize = 16;

/// The parser keeps this many stack nodes from one parse to the next: the one at the bottom of
/// the stack, and 50 to use again (MAX_NODE_POOL_SIZE). They count from the start, so that
/// `open` doesn't depend on whether the thread's parser has them yet.
const KEPT_NODES: usize = 51;

/// As in the runtime's own functions, running out of memory ends the process.
fn checked(new: *mut c_void, size: usize) -> *mut c_void {
    if new.is_null() && size > 0 {
        eprintln!("groovyfmt: out of memory");
        std::process::abort();
    }
    new
}

unsafe extern "C" fn counted_malloc(size: usize) -> *mut c_void {
    if size == STACK_NODE {
        NODES.set(NODES.get() + 1);
    } else if size == STACK_SUMMARY {
        // counts some errors twice
        ERRORS.set(ERRORS.get() + 1);
        OPEN.set(OPEN.get() + NODES.get().max(KEPT_NODES) + ERRORS.get() / 25);
    }
    // SAFETY: malloc takes any size
    checked(unsafe { malloc(size) }, size)
}

unsafe extern "C" fn counted_calloc(count: usize, size: usize) -> *mut c_void {
    LISTS.set(LISTS.get() + 1);
    // SAFETY: calloc takes any count and size
    checked(unsafe { calloc(count, size) }, count)
}

unsafe extern "C" fn counted_realloc(old: *mut c_void, size: usize) -> *mut c_void {
    LISTS.set(LISTS.get() + 1);
    // SAFETY: the runtime passes what one of these functions returned, or null
    checked(unsafe { realloc(old, size) }, size)
}

/// Has the runtime allocate through the functions above. Called before a parser is made.
pub fn count() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: all four use the C library's memory. Every parser in groovyfmt is made after
        // this call, so the runtime has allocated nothing before it and runs on no other thread.
        unsafe {
            tree_sitter::set_allocator(Some(tree_sitter::Allocator {
                malloc: counted_malloc,
                calloc: counted_calloc,
                realloc: counted_realloc,
                free,
            }));
        }
    });
}
