import SwiftUI

/// Tokens the Send surface needs that Theme.swift does not hold yet. Same names and values as
/// frontend/src/app/globals.css (`--sheet`, `--hover`, `--glass-border`); fold into Theme at integration.
enum ShareStyle {
    /// `--sheet`: the fill of sheets and popovers (a heavier blur sits under it).
    static let sheetFill = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.8, lightAlpha: 0.82)
    /// `--hover`: a pressed row.
    static let hover = Color.dynamic(dark: 0xFFFFFF, light: 0x1B1730, alpha: 0.08, lightAlpha: 0.06)
    /// `--glass-border`: .2 dark, .14 light.
    static let glassBorder = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.20, lightAlpha: 0.14)
}
