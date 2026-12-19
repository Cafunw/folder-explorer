//! Giving memory back once the desktop has been left alone for a few seconds.

use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;

/// Frees empty heap blocks, then lets Windows take the pages nobody uses: what was only needed to
/// start (shell extensions, COM, fonts) doesn't come back, the rest does with the next click.
pub fn idle() {
    unsafe {
        if let Ok(h) = GetProcessHeap() {
            HeapCompact(h, HEAP_FLAGS(0));
        }
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}
