//! Decoding and table view for Windows hardware resource registry values (kinds 8, 9, 10).

use crate::registry::{font::FontChoice, words};
use gpui_kit::component::{ActiveTheme as _, h_flex, label::Label, v_flex};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::registry::{
    resources::{
        AlternativeList, CM_RESOURCE_INTERRUPT_LATCHED, CM_RESOURCE_INTERRUPT_MESSAGE, FullDescriptor,
        IoDescriptor, IoKind, PartialDescriptor, PartialKind, ResourceError, decode_full_descriptor,
        decode_requirements_list, decode_resource_list,
    },
    value::{Kind, thousands},
};

/// Maximum total descriptor rows drawn in details; larger lists point the user to the bytes view.
pub const MAX_ROWS: usize = 200;

/// Whether `kind` is one of the three Windows hardware resource value kinds (8, 9, or 10).
pub fn is_resource_kind(kind: Kind) -> bool {
    matches!(kind.0, 8..=10)
}

/// Prepared table data for a decoded resource value, cached in `DetailsModel` across frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceModel {
    pub summary: Option<SharedString>,
    pub sections: Vec<ResourceSection>,
}

/// One bus descriptor (`REG_RESOURCE_LIST` / `REG_FULL_RESOURCE_DESCRIPTOR`) or one alternative list
/// (`REG_RESOURCE_REQUIREMENTS_LIST`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceSection {
    pub heading: SharedString,
    pub show_option: bool,
    pub rows: Vec<ResourceRow>,
}

/// One row of the decoded descriptor table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceRow {
    pub option: Option<SharedString>,
    pub kind: SharedString,
    pub range: SharedString,
    pub share: SharedString,
    pub flags: SharedString,
}

/// Decodes a resource value of kind 8, 9, or 10 into table sections.
pub fn decode(kind: Kind, data: &[u8]) -> Result<ResourceModel, ResourceError> {
    match kind.0 {
        8 => {
            let list = decode_resource_list(data)?;
            let sections = list.list.iter().map(section_from_full).collect();
            Ok(ResourceModel { summary: None, sections })
        }
        9 => {
            let full = decode_full_descriptor(data)?;
            Ok(ResourceModel { summary: None, sections: vec![section_from_full(&full)] })
        }
        10 => {
            let req = decode_requirements_list(data)?;
            let summary =
                format!("{} · Bus {} · Slot {}", req.interface.words(), req.bus_number, req.slot_number);
            let sections = req
                .alternatives
                .iter()
                .enumerate()
                .map(|(ix, alt)| section_from_alternative(ix, alt))
                .collect();
            Ok(ResourceModel { summary: Some(summary.into()), sections })
        }
        _ => Err(ResourceError::Truncated),
    }
}

fn section_from_full(full: &FullDescriptor) -> ResourceSection {
    let heading =
        format!("{} · Bus {} (v{}.{})", full.interface.words(), full.bus_number, full.version, full.revision);
    let rows = full.descriptors.iter().map(row_from_partial).collect();
    ResourceSection { heading: heading.into(), show_option: false, rows }
}

fn section_from_alternative(ix: usize, alt: &AlternativeList) -> ResourceSection {
    let heading = format!("Alternative {} (v{}.{})", ix + 1, alt.version, alt.revision);
    let rows = alt.descriptors.iter().map(row_from_io).collect();
    ResourceSection { heading: heading.into(), show_option: true, rows }
}

fn row_from_partial(desc: &PartialDescriptor) -> ResourceRow {
    let is_interrupt = matches!(desc.kind, PartialKind::Interrupt { .. });
    let (kind, range) = match &desc.kind {
        PartialKind::Null => ("Null".to_owned(), "—".to_owned()),
        PartialKind::Port { start, length } => ("Port".to_owned(), hex_range(*start, u64::from(*length))),
        PartialKind::Memory { start, length, large } => {
            (if *large { "Memory (large)" } else { "Memory" }.to_owned(), hex_range(*start, *length))
        }
        PartialKind::Interrupt { level, group, vector, affinity, message_count } => {
            let label = if message_count.is_some() { "Interrupt (MSI)" } else { "Interrupt" };
            let detail = match message_count {
                Some(count) => format!(
                    "Vector 0x{vector:x}, Level 0x{level:x}, Messages {count}, Affinity 0x{affinity:x} (Group {group})"
                ),
                None => {
                    format!("Vector 0x{vector:x}, Level 0x{level:x}, Affinity 0x{affinity:x} (Group {group})")
                }
            };
            (label.to_owned(), detail)
        }
        PartialKind::Dma { channel, port } => {
            ("DMA".to_owned(), format!("Channel 0x{channel:x}, Port 0x{port:x}"))
        }
        PartialKind::DeviceSpecific { data } => {
            ("Device specific".to_owned(), format!("{} bytes", thousands(data.len())))
        }
        PartialKind::BusNumber { start, length } => {
            ("Bus number".to_owned(), hex_range(u64::from(*start), u64::from(*length)))
        }
        PartialKind::DevicePrivate { data } => {
            ("Device private".to_owned(), format!("0x{:x}, 0x{:x}, 0x{:x}", data[0], data[1], data[2]))
        }
        PartialKind::Other { raw_type, .. } => (format!("Type {raw_type}"), "—".to_owned()),
    };
    ResourceRow {
        option: None,
        kind: kind.into(),
        range: range.into(),
        share: desc.share.words().into(),
        flags: format_flags(desc.flags, is_interrupt).into(),
    }
}

fn row_from_io(desc: &IoDescriptor) -> ResourceRow {
    let is_interrupt = matches!(desc.kind, IoKind::Interrupt { .. });
    let (kind, range) = match &desc.kind {
        IoKind::Null => ("Null".to_owned(), "—".to_owned()),
        IoKind::Port { length, alignment, min_address, max_address } => (
            "Port".to_owned(),
            format!("0x{min_address:x}–0x{max_address:x} (length 0x{length:x}, align 0x{alignment:x})"),
        ),
        IoKind::Memory { length, alignment, min_address, max_address, large } => (
            if *large { "Memory (large)" } else { "Memory" }.to_owned(),
            format!("0x{min_address:x}–0x{max_address:x} (length 0x{length:x}, align 0x{alignment:x})"),
        ),
        IoKind::Interrupt { min_vector, max_vector, group, targeted_processors, .. } => (
            "Interrupt".to_owned(),
            format!("0x{min_vector:x}–0x{max_vector:x}, Affinity 0x{targeted_processors:x} (Group {group})"),
        ),
        IoKind::Dma { min_channel, max_channel } => {
            ("DMA".to_owned(), format!("0x{min_channel:x}–0x{max_channel:x}"))
        }
        IoKind::BusNumber { length, min_bus, max_bus } => {
            ("Bus number".to_owned(), format!("0x{min_bus:x}–0x{max_bus:x} (length 0x{length:x})"))
        }
        IoKind::ConfigData { priority } => ("Config data".to_owned(), format!("Priority 0x{priority:x}")),
        IoKind::DevicePrivate { data } => {
            ("Device private".to_owned(), format!("0x{:x}, 0x{:x}, 0x{:x}", data[0], data[1], data[2]))
        }
        IoKind::Other { raw_type, .. } => (format!("Type {raw_type}"), "—".to_owned()),
    };
    ResourceRow {
        option: Some(desc.option_words().into()),
        kind: kind.into(),
        range: range.into(),
        share: desc.share.words().into(),
        flags: format_flags(desc.flags, is_interrupt).into(),
    }
}

fn hex_range(start: u64, length: u64) -> String {
    if length == 0 {
        format!("0x{start:x} (length 0x0)")
    } else {
        let end = start.saturating_add(length - 1);
        format!("0x{start:x}–0x{end:x}")
    }
}

fn format_flags(flags: u16, is_interrupt: bool) -> String {
    if !is_interrupt {
        return format!("0x{flags:04x}");
    }
    let mut notes = Vec::new();
    if flags & CM_RESOURCE_INTERRUPT_LATCHED != 0 {
        notes.push("Latched");
    } else {
        notes.push("Level");
    }
    if flags & CM_RESOURCE_INTERRUPT_MESSAGE != 0 {
        notes.push("Message");
    }
    format!("0x{flags:04x} ({})", notes.join(", "))
}

/// Renders the decoded resource list as one table per descriptor/alternative section.
pub fn render(model: &ResourceModel, font: &FontChoice, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let header_bg = theme.muted;
    let stripe_bg = theme.table_even;
    let mono = font.family.clone().unwrap_or_else(|| theme.mono_font_family.clone());
    let text_family = font.family.clone();
    let font_size = font.size.map(|s| px(f32::from(s)));
    let line_height = font.label_line_height();

    let summary = model.summary.as_ref().map(|text| {
        Label::new(text.clone()).id("reg-res-summary").selectable(true).text_xs().text_color(muted)
    });

    let total_rows: usize = model.sections.iter().map(|section| section.rows.len()).sum();
    let mut remaining = MAX_ROWS;
    let mut sections = Vec::new();
    for (sec_ix, section) in model.sections.iter().enumerate() {
        if remaining == 0 && !section.rows.is_empty() {
            break;
        }
        let take = section.rows.len().min(remaining);
        remaining = remaining.saturating_sub(take);

        let header = h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .when(section.show_option, |this| {
                this.child(div().w(px(108.)).flex_none().child(words::RES_COL_OPTION))
            })
            .child(div().w(px(116.)).flex_none().child(words::RES_COL_KIND))
            .child(div().flex_1().min_w_0().child(words::RES_COL_RANGE))
            .child(div().w(px(120.)).flex_none().child(words::RES_COL_SHARE))
            .child(div().w(px(136.)).flex_none().child(words::RES_COL_FLAGS));

        let rows = section.rows[..take].iter().enumerate().map(|(row_ix, row)| {
            let mono_range = mono.clone();
            let mono_flags = mono.clone();
            let style_cell = |label: Label, family: Option<SharedString>| {
                let label = match family {
                    Some(family) => label.font_family(family),
                    None => label,
                };
                match font_size {
                    Some(size) => label.text_size(size).line_height(line_height),
                    None => label.text_xs(),
                }
            };
            h_flex()
                .debug_selector(move || format!("reg-res-row-{sec_ix}-{row_ix}"))
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .items_start()
                .when(!row_ix.is_multiple_of(2), |this| this.bg(stripe_bg))
                .when(row_ix > 0, |this| this.border_t_1().border_color(border))
                .when_some(row.option.clone(), |this, option| {
                    this.child(
                        div().w(px(108.)).flex_none().child(style_cell(
                            Label::new(option)
                                .id(SharedString::from(format!("reg-res-opt-{sec_ix}-{row_ix}")))
                                .selectable(true),
                            text_family.clone(),
                        )),
                    )
                })
                .child(
                    div().w(px(116.)).flex_none().child(style_cell(
                        Label::new(row.kind.clone())
                            .id(SharedString::from(format!("reg-res-kind-{sec_ix}-{row_ix}")))
                            .selectable(true),
                        text_family.clone(),
                    )),
                )
                .child(
                    div().flex_1().min_w_0().child(style_cell(
                        Label::new(row.range.clone())
                            .id(SharedString::from(format!("reg-res-range-{sec_ix}-{row_ix}")))
                            .selectable(true),
                        Some(mono_range),
                    )),
                )
                .child(
                    div().w(px(120.)).flex_none().child(style_cell(
                        Label::new(row.share.clone())
                            .id(SharedString::from(format!("reg-res-share-{sec_ix}-{row_ix}")))
                            .selectable(true),
                        text_family.clone(),
                    )),
                )
                .child(
                    div().w(px(136.)).flex_none().child(style_cell(
                        Label::new(row.flags.clone())
                            .id(SharedString::from(format!("reg-res-flags-{sec_ix}-{row_ix}")))
                            .selectable(true),
                        Some(mono_flags),
                    )),
                )
        });

        sections.push(
            v_flex()
                .w_full()
                .gap_1()
                .child(
                    Label::new(section.heading.clone())
                        .id(("reg-res-sec", sec_ix))
                        .selectable(true)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted),
                )
                .child(
                    v_flex()
                        .w_full()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(border)
                        .overflow_hidden()
                        .child(header)
                        .children(rows),
                ),
        );
    }

    let more = (total_rows > MAX_ROWS).then(|| {
        div().debug_selector(|| "reg-res-more".into()).child(
            Label::new(words::resources_more(total_rows - MAX_ROWS))
                .id("reg-res-more")
                .selectable(true)
                .text_xs()
                .text_color(muted),
        )
    });

    v_flex()
        .id("reg-resources")
        .w_full()
        .gap_2p5()
        .children(summary)
        .children(sections)
        .children(more)
        .into_any_element()
}
