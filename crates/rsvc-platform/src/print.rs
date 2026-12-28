//! Windows GDI printing for the Registry tab: printer selection dialog (`PrintDlgExW`), headless
//! print-to-file (`CreateDCW` + `DOCINFOW.lpszOutput`), fixed-pitch Consolas 9 pt page layout, and
//! automatic abort on drop if a print job is not ended cleanly.

use rsvc_core::source::{Problem, SourceError};
use std::{ffi::c_void, path::Path, sync::Arc};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL, HWND, S_FALSE, S_OK},
        Graphics::Gdi::{
            CLIP_DEFAULT_PRECIS, CreateDCW, CreateFontW, DEFAULT_CHARSET, DEFAULT_QUALITY, DeleteDC,
            DeleteObject, FW_NORMAL, GetDeviceCaps, GetTextMetricsW, HDC, HFONT, HGDIOBJ, HORZRES,
            LOGPIXELSX, LOGPIXELSY, OUT_DEFAULT_PRECIS, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY,
            PHYSICALWIDTH, SelectObject, SetBkMode, TEXTMETRICW, TRANSPARENT, TextOutW, VERTRES,
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{
            Controls::Dialogs::{
                CommDlgExtendedError, PD_NOPAGENUMS, PD_NOSELECTION, PD_RESULT_PRINT, PD_RETURNDC,
                PD_USEDEVMODECOPIESANDCOLLATE, PDERR_NODEFAULTPRN, PDERR_NODEVICES, PRINTDLGEXW, PrintDlgExW,
                START_PAGE_GENERAL,
            },
            Input::KeyboardAndMouse::GetActiveWindow,
            WindowsAndMessaging::GetDesktopWindow,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const MARGIN_MM: f64 = 15.0;
const MM_PER_INCH: f64 = 25.4;
const FONT_POINTS: i32 = 9;
/// `FIXED_PITCH (0x01) | FF_MODERN (0x30)` for `CreateFontW`.
const FIXED_MODERN: u32 = 0x01 | 0x30;

/// RAII guard for COM apartment initialization on the printer dialog thread.
struct ComGuard(bool);

impl ComGuard {
    fn enter() -> Self {
        // SAFETY: `PrintDlgExW` requires COM STA initialized on the calling thread; paired with
        // `CoUninitialize` in `Drop` only when `CoInitializeEx` succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr == S_OK || hr == S_FALSE)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` call on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Frees `HGLOBAL` handles returned by `PrintDlgExW` (`hDevMode` / `hDevNames`).
fn free_global(handle: HGLOBAL) {
    if !handle.is_invalid() {
        // SAFETY: `handle` was allocated by `PrintDlgExW` and is freed once here.
        unsafe {
            let _ = GlobalFree(Some(handle));
        }
    }
}

/// RAII wrapper around a Win32 printer device context (`HDC`) and its selected fixed-width font.
pub struct Printer {
    hdc: HDC,
    font: HFONT,
    old_font: HGDIOBJ,
    output_file: Option<HSTRING>,
    columns: usize,
    lines: usize,
    origin_x: i32,
    origin_y: i32,
    line_height: i32,
    doc_started: bool,
}

// SAFETY: A `Printer` has exclusive ownership of its GDI `HDC` and `HFONT` handles and is only moved
// between threads between distinct lifecycle stages (never used concurrently from two threads).
unsafe impl Send for Printer {}

impl Printer {
    fn from_dc(hdc: HDC, output_file: Option<HSTRING>) -> Result<Self, SourceError> {
        // SAFETY: `hdc` is a valid printer DC returned by `PrintDlgExW` or `CreateDCW`.
        let (dpi_x, dpi_y, phys_w, phys_h, off_x, off_y, horz_res, vert_res) = unsafe {
            (
                GetDeviceCaps(Some(hdc), LOGPIXELSX).max(72),
                GetDeviceCaps(Some(hdc), LOGPIXELSY).max(72),
                GetDeviceCaps(Some(hdc), PHYSICALWIDTH),
                GetDeviceCaps(Some(hdc), PHYSICALHEIGHT),
                GetDeviceCaps(Some(hdc), PHYSICALOFFSETX),
                GetDeviceCaps(Some(hdc), PHYSICALOFFSETY),
                GetDeviceCaps(Some(hdc), HORZRES),
                GetDeviceCaps(Some(hdc), VERTRES),
            )
        };

        let height = -((FONT_POINTS * dpi_y + 36) / 72);
        // SAFETY: `w!("Consolas")` is a static null-terminated wide string; returned `HFONT` is deleted
        // in `Drop` (or immediately on failure below).
        let font = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                DEFAULT_QUALITY,
                FIXED_MODERN,
                w!("Consolas"),
            )
        };
        if font.is_invalid() {
            // SAFETY: `hdc` is owned by this constructor and has not been handed to a `Printer`.
            unsafe {
                let _ = DeleteDC(hdc);
            }
            return Err(problem("Could not create the printer font."));
        }

        // SAFETY: `hdc` and `font` are valid; `old_font` is restored in `Drop` before deleting `font`.
        let old_font = unsafe { SelectObject(hdc, font.into()) };
        let mut tm = TEXTMETRICW::default();
        // SAFETY: `hdc` is valid and `tm` is a live local struct.
        let got_tm = unsafe { GetTextMetricsW(hdc, &mut tm) }.as_bool();
        if !got_tm {
            // SAFETY: restoring the previous font and releasing our owned font and DC on failure.
            unsafe {
                SelectObject(hdc, old_font);
                let _ = DeleteObject(font.into());
                let _ = DeleteDC(hdc);
            }
            return Err(problem("Could not measure the printer font."));
        }

        let char_w = tm.tmAveCharWidth.max(1);
        let line_height = (tm.tmHeight + tm.tmExternalLeading).max(1);
        let margin_x = ((MARGIN_MM / MM_PER_INCH) * f64::from(dpi_x)).round() as i32;
        let margin_y = ((MARGIN_MM / MM_PER_INCH) * f64::from(dpi_y)).round() as i32;

        let origin_x = (margin_x - off_x).max(0);
        let origin_y = (margin_y - off_y).max(0);
        let right =
            if phys_w > 0 { (phys_w - margin_x - off_x).min(horz_res) } else { (horz_res - margin_x).max(0) };
        let bottom =
            if phys_h > 0 { (phys_h - margin_y - off_y).min(vert_res) } else { (vert_res - margin_y).max(0) };
        let usable_w = (right - origin_x).max(char_w * 8);
        let usable_h = (bottom - origin_y).max(line_height * 4);
        let columns = (usable_w / char_w).max(8) as usize;
        let lines = (usable_h / line_height).max(4) as usize;

        Ok(Self {
            hdc,
            font,
            old_font,
            output_file,
            columns,
            lines,
            origin_x,
            origin_y,
            line_height,
            doc_started: false,
        })
    }

    /// Printable grid size `(columns, lines)` for Consolas 9 pt with 15 mm margins.
    pub fn size(&self) -> (usize, usize) {
        (self.columns, self.lines)
    }

    /// Begins a print document named `title`.
    pub fn start(&mut self, title: &str) -> Result<(), SourceError> {
        let doc_name = HSTRING::from(title);
        let output = self.output_file.as_ref().map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr()));
        let info = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: PCWSTR(doc_name.as_ptr()),
            lpszOutput: output,
            lpszDatatype: PCWSTR::null(),
            fwType: 0,
        };
        // SAFETY: `self.hdc` is valid and `doc_name` / `self.output_file` stay alive for `StartDocW`.
        let job_id = unsafe { StartDocW(self.hdc, &info) };
        if job_id <= 0 {
            return Err(problem("Could not start the print job."));
        }
        self.doc_started = true;
        Ok(())
    }

    /// Prints one page of monospace lines.
    pub fn page(&mut self, lines: &[String]) -> Result<(), SourceError> {
        // SAFETY: `self.hdc` is an active printer document DC.
        if unsafe { StartPage(self.hdc) } <= 0 {
            return Err(problem("Could not start a printed page."));
        }
        // SAFETY: `self.hdc` is valid; re-selecting `self.font` guards against drivers that reset DC state
        // across `StartPage`.
        unsafe {
            SelectObject(self.hdc, self.font.into());
            SetBkMode(self.hdc, TRANSPARENT);
        }
        let mut wide = Vec::new();
        for (ix, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            wide.clear();
            wide.extend(line.encode_utf16());
            let y = self.origin_y + (ix as i32).saturating_mul(self.line_height);
            // SAFETY: `self.hdc` is valid and `wide` holds the exact UTF-16 slice length.
            let ok = unsafe { TextOutW(self.hdc, self.origin_x, y, &wide) }.as_bool();
            if !ok {
                return Err(problem("Could not write text to the printed page."));
            }
        }
        // SAFETY: balances `StartPage` on `self.hdc`.
        if unsafe { EndPage(self.hdc) } <= 0 {
            return Err(problem("Could not finish a printed page."));
        }
        Ok(())
    }

    /// Finishes the print document cleanly.
    pub fn end(&mut self) -> Result<(), SourceError> {
        if !self.doc_started {
            return Ok(());
        }
        self.doc_started = false;
        // SAFETY: balances `StartDocW` on `self.hdc`.
        if unsafe { EndDoc(self.hdc) } <= 0 {
            return Err(problem("Could not finish the print job."));
        }
        Ok(())
    }

    /// Cancels an active print document without committing partial output.
    pub fn abort(&mut self) {
        if !self.doc_started {
            return;
        }
        self.doc_started = false;
        // SAFETY: balances `StartDocW` on `self.hdc`.
        unsafe {
            let _ = AbortDoc(self.hdc);
        }
    }
}

impl Drop for Printer {
    fn drop(&mut self) {
        if self.doc_started {
            self.abort();
        }
        // SAFETY: restores the previous GDI font before deleting our owned `HFONT` and printer `HDC`.
        unsafe {
            SelectObject(self.hdc, self.old_font);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// Returns the active window handle of the calling thread (to own modal Windows dialogs), if any.
pub fn active_window() -> Option<isize> {
    // SAFETY: `GetActiveWindow` has no preconditions and returns the active HWND of the calling thread.
    let hwnd = unsafe { GetActiveWindow() };
    (!hwnd.is_invalid()).then_some(hwnd.0 as isize)
}

/// Opens the standard Windows print dialog (`PrintDlgExW`) on the calling thread.
///
/// Returns `Ok(None)` when the user cancels, or an error in plain English if no printer is installed.
pub fn choose(owner: Option<isize>) -> Result<Option<Printer>, SourceError> {
    let _com = ComGuard::enter();
    let hwnd = match owner.filter(|&raw| raw != 0) {
        Some(raw) => HWND(raw as *mut c_void),
        // SAFETY: `GetDesktopWindow` has no preconditions and returns a valid non-null HWND required by
        // `PrintDlgExW`.
        None => unsafe { GetDesktopWindow() },
    };

    let mut pd = PRINTDLGEXW {
        lStructSize: size_of::<PRINTDLGEXW>() as u32,
        hwndOwner: hwnd,
        Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        nStartPage: START_PAGE_GENERAL,
        ..Default::default()
    };

    // SAFETY: `pd` has its exact `lStructSize`, a non-null `hwndOwner`, and COM STA is initialized on this
    // thread. Any `hDevMode`, `hDevNames`, and unused `hDC` returned by Windows are freed below.
    let result = unsafe { PrintDlgExW(&mut pd) };
    free_global(pd.hDevMode);
    free_global(pd.hDevNames);

    if let Err(err) = result {
        if !pd.hDC.is_invalid() {
            // SAFETY: freeing any DC returned alongside an error.
            unsafe {
                let _ = DeleteDC(pd.hDC);
            }
        }
        // SAFETY: queries the last common-dialog error on this thread.
        let ext = unsafe { CommDlgExtendedError() };
        if ext == PDERR_NODEFAULTPRN || ext == PDERR_NODEVICES {
            return Err(problem("No printer is installed on this PC."));
        }
        return Err(crate::error::source_error(err));
    }

    if pd.dwResultAction != PD_RESULT_PRINT {
        if !pd.hDC.is_invalid() {
            // SAFETY: user cancelled or only applied settings; release any DC returned by `PrintDlgExW`.
            unsafe {
                let _ = DeleteDC(pd.hDC);
            }
        }
        return Ok(None);
    }

    if pd.hDC.is_invalid() {
        return Err(problem("No printer is installed on this PC."));
    }
    Printer::from_dc(pd.hDC, None).map(Some)
}

/// Opens a named printer directly to write into `file` without showing a dialog (used by `rsvc-probe`).
pub fn to_file(printer_name: &str, file: &Path) -> Result<Printer, SourceError> {
    let device = HSTRING::from(printer_name);
    // SAFETY: `device` is a valid null-terminated UTF-16 string; returned `HDC` is wrapped in `Printer`
    // which frees it with `DeleteDC`.
    let hdc = unsafe { CreateDCW(PCWSTR::null(), &device, PCWSTR::null(), None) };
    if hdc.is_invalid() {
        return Err(problem(format!("Could not open printer \"{printer_name}\".")));
    }
    Printer::from_dc(hdc, Some(HSTRING::from(file.as_os_str())))
}

fn problem(message: impl Into<Arc<str>>) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}
