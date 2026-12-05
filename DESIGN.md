---
name: Bear
description: Quiet, compact, and direct native workspace for coding with agents.
colors:
  light-primary: "#1c1917"
  light-on-primary: "#fafaf9"
  light-primary-hover: "#292524"
  light-primary-active: "#0c0a09"
  dark-primary: "#e7e5e4"
  dark-on-primary: "#1c1917"
  dark-primary-hover: "#fafaf9"
  dark-primary-active: "#d6d3d1"
  light-workspace: "#ffffff"
  light-sidebar: "#fafaf9"
  light-sidebar-selection: "#f5f5f4"
  light-muted-surface: "#f5f5f4"
  light-secondary-hover: "#efeeed"
  light-popover: "#ffffff"
  light-divider: "#e7e5e4"
  light-text: "#0c0a09"
  light-muted-text: "#79716b"
  light-input-border: "#e7e5e4"
  light-focus: "#a6a09b"
  dark-workspace: "#0c0a09"
  dark-sidebar: "#1c1917"
  dark-sidebar-selection: "#292524"
  dark-muted-surface: "#292524"
  dark-secondary-hover: "#33302e"
  dark-popover: "#0c0a09"
  dark-divider: "#ffffff1a"
  dark-text: "#fafaf9"
  dark-muted-text: "#a6a09b"
  dark-input-border: "#ffffff26"
  dark-focus: "#79716b"
  light-danger: "#e7000b"
  dark-danger: "#ff6467"
  light-attention: "#9a470c"
  dark-attention: "#f6aa61"
  light-ready: "#177243"
  dark-ready: "#63ce91"
  light-working: "#285eaa"
  dark-working: "#7fb3ff"
  light-settled: "#5d6576"
  dark-settled: "#aaa7bc"
typography:
  headline:
    fontFamily: "Nunito Sans"
    fontSize: "1.25rem"
    fontWeight: 600
  title:
    fontFamily: "Nunito Sans"
    fontSize: "1.125rem"
    fontWeight: 600
  section-title:
    fontFamily: "Nunito Sans"
    fontSize: "0.875rem"
    fontWeight: 600
  body:
    fontFamily: "Nunito Sans"
    fontSize: "0.875rem"
    lineHeight: 1.55
  label:
    fontFamily: "Nunito Sans"
    fontSize: "0.8125rem"
    fontWeight: 500
  sidebar-meta:
    fontFamily: "Nunito Sans"
    fontSize: "0.75rem"
  command-output:
    fontFamily: "Menlo"
    fontSize: "0.75rem"
    lineHeight: "18px"
rounded:
  attachment: "5px"
  control: "8px"
  panel: "10px"
  circular-action: "999px"
spacing:
  panel-gap: "8px"
  field-gap: "0.25rem"
  toolbar-gap: "0.5rem"
  composer-inset: "0.75rem"
  content-inset: "1rem"
  settings-inset: "1.25rem"
components:
  send-light:
    backgroundColor: "{colors.light-primary}"
    textColor: "{colors.light-on-primary}"
    rounded: "{rounded.circular-action}"
    size: "2rem"
  send-dark:
    backgroundColor: "{colors.dark-primary}"
    textColor: "{colors.dark-on-primary}"
    rounded: "{rounded.circular-action}"
    size: "2rem"
  button-ghost:
    backgroundColor: "transparent"
    rounded: "{rounded.control}"
    height: "1.5rem"
  settings-input:
    rounded: "{rounded.control}"
    height: "2rem"
  conversation-row:
    rounded: "{rounded.control}"
  attachment-chip:
    rounded: "{rounded.attachment}"
    height: "1.25rem"
  settings-group:
    rounded: "{rounded.panel}"
  workspace-panel-light:
    backgroundColor: "{colors.light-workspace}"
    rounded: "{rounded.panel}"
  workspace-panel-dark:
    backgroundColor: "{colors.dark-workspace}"
    rounded: "{rounded.panel}"
  composer:
    rounded: "{rounded.panel}"
    padding: "{spacing.composer-inset}"
---

# Design System: Bear

## Overview

**Creative North Star: "Quiet Workbench"**

Bear is quiet, compact, and direct. The conversation occupies the center, with task navigation on the left, workspace tools on the right, and Terminal, Traces, and Background below the conversation and documents. The app uses Lunaris’s Paper & Ink palette, compact controls, and rounded panels with narrow gutters.

Meaningful state gets a stronger signal. A primary action has a high-contrast fill, an active row has a tonal highlight, and an attention item pairs a colored icon with a label and a reason.

**Key Characteristics**

- Paper-white surfaces in light mode and warm stone surfaces in dark mode
- Compact Nunito Sans controls and readable transcript columns
- Status color paired with text or icon shape

## Colors

### Primary

Deep Ink is the primary fill in light mode, and Hairline Stone is the primary fill in dark mode. Use it for the circular send action and selected settings choices. Hover and pressed states move along the same neutral scale.

### Neutral

The workspace uses Clear Paper in light mode and Warm Ink in dark mode. The window surround and navigation use Pale Paper or Deep Ink, respectively. Muted stone fills mark selections and controls. Hairline borders outline panels and fields. Muted text carries hints and metadata. The transcript blends its muted role toward the foreground for stronger legibility.

### Status

Danger uses Lunaris’s Signal Red. Attention is amber, Ready is green, Working is blue, and Settled is slate. The conversation sidebar pairs each color with a distinct icon and a named group. An attention row adds a specific reason beneath its title.

Palette overrides live in [ui.rs](src/ui.rs) and conversation status colors live in [sidebar.rs](src/conversation/sidebar.rs).

## Typography

Bundled Nunito Sans is the interface and prose family in both appearances. The starter prompt is the largest recurring workspace heading (20 at the default scale), followed by shared headings (18), section titles and transcript prose (14), form labels and conversation rows (13), and sidebar metadata (12). Headings and selected conversation titles use semibold. Most prose stays regular.

Assistant Markdown uses a line-height multiplier of 1.55. Markdown file previews use 1.65 with more space between blocks. Command output uses Menlo on macOS, at 12 with an 18-pixel line height. [Font setup](src/fonts.rs) · [Shared type](src/ui.rs) · [Markdown](src/conversation/markdown_view.rs) · [Transcript](src/conversation/transcript.rs)

## Layout

The window opens at 1120 × 740 with a 640 × 440 minimum. An 8-pixel inset surrounds the workspace, and 8-pixel gutters separate its panels. The sidebars start from preferred widths of 288 and 336 and can be resized from the gutters. Below 900 logical pixels, the right sidebar defaults closed and overlays the workspace when opened. In wider windows it shares the row with the main pane. The bottom panel keeps its tab strip visible when collapsed. In narrow windows the right sidebar overlay ends above the bottom panel.

The launch form and composer column cap at 736 pixels, assistant responses at 700, and settings at 720. Outgoing messages align right and cap at 88% of the content width or 620 pixels, whichever is smaller. Toolbar controls wrap as space tightens. Compact gaps group related controls, with larger insets around the composer and settings content. [Workspace](src/conversation.rs) · [Sidebar sizing](src/conversation/sidebar.rs) · [Transcript](src/conversation/transcript.rs) · [Settings](src/settings.rs) · [Window](src/main.rs)

## Elevation & Depth

Conversation navigation, the conversation, workspace tools, side chats, and the bottom dock share the same paper fill and one-pixel outline. The window canvas shows through the gutters. Settings groups, previews, and the composer use the same frame. Internal dividers separate related content within a panel. Standard bordered fields carry the library's small control shadow. Popovers use a stronger shadow to sit above the workspace, and the floating scroll-to-end button uses a small shadow.

The sidebar toggle animates over 180 ms with a cubic ease-out. On macOS it switches immediately when Reduce Motion is enabled. Sidebar icons indicate the available open or close action. Resize gutters use short grips that strengthen on hover and press, with a separate highlight when focused. [Workspace](src/conversation.rs) · [Sidebar motion](src/conversation/sidebar.rs) · [Resize grips](src/ui.rs)

## Shapes

Buttons, tabs, and settings inputs use an 8-pixel radius. Attachment chips use 5 pixels. Panels, settings groups, and the composer use a 10-pixel radius. Outgoing message bubbles use 12 pixels at the default scale. The send, stop, and scroll-to-end controls use circular silhouettes. [Composer and actions](src/conversation.rs) · [Attachments](src/conversation/attachments.rs) · [Settings](src/settings.rs)

## Components

| Component | Treatment |
| --- | --- |
| Send and toolbar buttons | Send is a 32-pixel circle with a 16-pixel arrow and the primary fill. Secondary toolbar actions often use compact ghost buttons with a tonal hover or pressed fill. Library buttons supply the focus treatment. |
| Settings fields | A medium-weight label and tight gap lead into a bordered, rounded GPUI input. The library changes the border on focus and gives disabled inputs the muted surface. |
| Conversation navigation | Collapsible groups have compact headers with an icon, count, and chevron. A selected row uses semibold text and a filled background. A long title truncates, with the full title and status available in its tooltip. The Settle action appears on hover or keyboard focus. |
| Attachment chips | Small outlined controls pair a file-type icon with a bounded filename. Draft chips let the user remove a file. Sent chips open attachment details. |
| Settings groups | One border wraps related rows. A leading icon, title, supporting text, and a trailing chevron identify a destination. Dividers follow the interior rows. |
| Composer | A multiline input sits inside a rounded, bordered panel. Attachments sit between the editor and its controls. Provider and model selection stay at the lower left, with attachment and send actions at the right. |
| Document tabs | A muted fill marks the active tab. Hover and press use stronger fills within the same footprint. Copy shows a checkmark and a “Copied” tooltip. |
| Transcript | Outgoing messages use a tinted bubble. Assistant replies use the workspace surface and render as Markdown. Hover or keyboard focus reveals message metadata and the copy action. Copy confirmation stays visible briefly after the pointer moves away. Expandable activity sits alongside the conversation flow, and command output uses a scrollable monospace panel. |

## Do's and Don'ts

- Do reuse the theme roles so new desktop surfaces follow System, Light, and Dark.
- Do pair task status color with a recognizable icon or a readable label.
- Do keep the conversation usable as sidebars resize, collapse, or overlay it.
- Do preserve built-in focus handling when composing native controls.
