import SwiftUI
import UIKit

// The Settings row primitives: a Swift translation of frontend/src/components/settings/rows.tsx
// (switch, value, button, segmented, radio list, input, eyebrow, intro, note) and the dialog card of
// rows/SettingsDialog.tsx. One set for every Settings page. Values are the web's Tailwind values in points.

// MARK: Local tokens
// Not in Theme.swift yet (the home workstream owns it). Same names as the web's tokens; if Theme.swift
// gains them, delete these.
extension Theme {
    /// `--seg-on`: the selected pill of a segmented control.
    static let segOn = Color.dynamic(dark: 0xF3EEF6, light: 0xFFFFFF, alpha: 0.16, lightAlpha: 0.95)
    /// `--track`: an unchecked switch, a progress track.
    static let track = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.12, lightAlpha: 0.10)
    /// `--scrim`: behind a dialog.
    static let scrim = Color.dynamic(dark: 0x0E0D1C, light: 0x1B1730, alpha: 0.5, lightAlpha: 0.25)
    /// `--glass-edge`: the 0.5 pt border of glass (the light value is .14, Theme.border's is .20).
    static let glassEdge = Color.dynamic(dark: 0xF3EEF6, light: 0x1B1730, alpha: 0.2, lightAlpha: 0.14)
    /// `--glass-sheet`.
    static let glassSheet = Color.dynamic(dark: 0x1E1B34, light: 0xF7F5FB, alpha: 0.8, lightAlpha: 0.82)
    /// `--pink-fill` (10 %): a selected chip.
    static let pinkFill = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A, alpha: 0.10, lightAlpha: 0.08)
    /// `--pink-fill-2` (20 %): a chosen "who asked" chip.
    static let pinkFill2 = Color.dynamic(dark: 0xFF4FA3, light: 0xE0348A, alpha: 0.20, lightAlpha: 0.16)
    /// Background under the sheet: the web's `bg-a` (96 % of the app background).
    static let backgroundFade = Color.dynamic(dark: 0x151328, light: 0xF7F5FB, alpha: 0.96)
}

// MARK: Glass
/// `.glass`: translucent fill, blur, 0.5 pt edge and a 1 pt top highlight.
struct SettingsGlass<S: InsettableShape>: ViewModifier {
    let shape: S
    var fill: Color = Theme.glass

    func body(content: Content) -> some View {
        content
            .background(shape.fill(fill))
            .background(.ultraThinMaterial, in: shape)
            .overlay(shape.strokeBorder(Theme.glassEdge, lineWidth: 0.5))
            .clipShape(shape)
    }
}

extension View {
    func settingsGlass<S: InsettableShape>(_ shape: S, fill: Color = Theme.glass) -> some View {
        modifier(SettingsGlass(shape: shape, fill: fill))
    }

    /// The web's `.press`: scale to 0.97 while pressed.
    func settingsPress() -> some View { buttonStyle(SettingsPressStyle()) }
}

struct SettingsPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// Haptics for controls that change a setting.
enum SettingsHaptics {
    static func select() { UISelectionFeedbackGenerator().selectionChanged() }
    static func success() { UINotificationFeedbackGenerator().notificationOccurred(.success) }
    static func warning() { UINotificationFeedbackGenerator().notificationOccurred(.warning) }
}

// MARK: Text styles
extension View {
    /// `text-row-title`: 16 / 600, -0.01em.
    func rowTitleStyle() -> some View {
        font(Theme.body(16, weight: .semibold)).tracking(-0.16).foregroundStyle(Theme.foreground)
    }

    /// `mt-[3px] text-[13px] leading-[1.45]` in ink-muted.
    func rowDescriptionStyle(color: Color = Theme.muted) -> some View {
        font(Theme.body(13)).lineSpacing(3.3).foregroundStyle(color)
    }
}

/// The rule between rows and the card's top and bottom edges.
struct SettingsRule: View {
    var body: some View { Rectangle().fill(Theme.rule).frame(height: 1) }
}

// MARK: Eyebrow, intro, note
/// Mono eyebrow over a card (12, 0.14em, UPPERCASE, pink). `pb-1.5 pt-1`.
struct SettingsEyebrow: View {
    let text: String
    var color: Color = Theme.pink

    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(1.68)
            .foregroundStyle(color)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 4)
            .padding(.bottom, 6)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A group: eyebrow title, an optional description, then the rows between hairline rules. `mb-6`.
struct SettingsCard<Content: View>: View {
    var title: String? = nil
    var description: String? = nil
    var bottom: CGFloat = 24
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let title { SettingsEyebrow(text: title) }
            if let description {
                Text(description)
                    .font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.dim)
                    .padding(.bottom, 10)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(spacing: 0) {
                SettingsRule()
                _VariadicRows { content() }
                SettingsRule()
            }
        }
        .padding(.bottom, bottom)
    }
}

/// Puts a hairline between the children of a ViewBuilder (the web's `divide-y divide-rule`).
/// `_VariadicView` is what `Group(subviews:)` replaces from iOS 18; the deployment target here is 16.4.
struct _DividedStack: _VariadicView_UnaryViewRoot {
    func body(children: _VariadicView.Children) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(children.enumerated()), id: \.offset) { index, child in
                if index > 0 { SettingsRule() }
                child
            }
        }
    }
}

struct _VariadicRows<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View { _VariadicView.Tree(_DividedStack()) { content() } }
}

/// `SettingsIntro`: the serif lede at the top of a page (17 / 1.5, ink-muted). `mb-6`.
struct SettingsIntro: View {
    let text: String
    var body: some View {
        Text(text)
            .font(Theme.serif(17)).lineSpacing(6.5).foregroundStyle(Theme.muted)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.bottom, 24)
    }
}

/// `SettingsNote`: the small note under a group (13 / 1.5, dim). `mt-3`.
struct SettingsNote: View {
    let text: String
    var top: CGFloat = 12
    var color: Color = Theme.dim
    var body: some View {
        Text(text)
            .font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(color)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, top)
    }
}

// MARK: Rows
/// The base row: padding 15 0, title and description on the left, a control on the right.
struct SettingsRow<Control: View, Below: View>: View {
    var title: String?
    var description: String? = nil
    var descriptionColor: Color = Theme.muted
    @ViewBuilder var control: () -> Control
    @ViewBuilder var below: () -> Below

    var body: some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 0) {
                if let title { Text(title).rowTitleStyle().fixedSize(horizontal: false, vertical: true) }
                if let description {
                    Text(description).rowDescriptionStyle(color: descriptionColor)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 3)
                }
                below()
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control()
        }
        .padding(.vertical, 15)
        .frame(minHeight: 44)
    }
}

extension SettingsRow where Control == EmptyView, Below == EmptyView {
    init(title: String?, description: String? = nil, descriptionColor: Color = Theme.muted) {
        self.init(title: title, description: description, descriptionColor: descriptionColor,
                  control: { EmptyView() }, below: { EmptyView() })
    }
}

extension SettingsRow where Below == EmptyView {
    init(title: String?, description: String? = nil, descriptionColor: Color = Theme.muted,
         @ViewBuilder control: @escaping () -> Control) {
        self.init(title: title, description: description, descriptionColor: descriptionColor,
                  control: control, below: { EmptyView() })
    }
}

/// The switch of a settings row: 44 x 26, 2 pt padding, 22 pt white knob, pink when on.
struct SettingsSwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button {
            configuration.isOn.toggle()
        } label: {
            ZStack(alignment: configuration.isOn ? .trailing : .leading) {
                Capsule().fill(configuration.isOn ? Theme.pink : Theme.track)
                Circle().fill(Color.white).frame(width: 22, height: 22)
                    .shadow(color: .black.opacity(0.22), radius: 1.5, y: 1)
                    .padding(2)
            }
            .frame(width: 44, height: 26)
            .contentShape(Rectangle().inset(by: -10))
            .animation(.spring(response: 0.25, dampingFraction: 0.8), value: configuration.isOn)
        }
        .buttonStyle(.plain)
    }
}

/// A switch row: the text is the switch's label, so tapping it toggles. `mt-px` on the switch.
struct SwitchRow: View {
    let title: String
    var description: String? = nil
    var descriptionColor: Color = Theme.muted
    @Binding var isOn: Bool
    var disabled: Bool = false

    init(title: String, description: String? = nil, descriptionColor: Color = Theme.muted, isOn: Binding<Bool>, disabled: Bool = false) {
        self.title = title
        self.description = description
        self.descriptionColor = descriptionColor
        self._isOn = isOn
        self.disabled = disabled
    }

    var body: some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 0) {
                Text(title).rowTitleStyle().fixedSize(horizontal: false, vertical: true)
                if let description {
                    Text(description).rowDescriptionStyle(color: descriptionColor).fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 3)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { if !disabled { isOn.toggle() } }
            Toggle(title, isOn: $isOn).labelsHidden().toggleStyle(SettingsSwitchStyle())
                .padding(.top, 1)
        }
        .padding(.vertical, 15)
        .frame(minHeight: 44)
        .opacity(disabled ? 0.5 : 1)
        .allowsHitTesting(!disabled)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(isOn ? "On" : "Off")
        .accessibilityAction { if !disabled { isOn.toggle() } }
        .onChange(of: isOn) { _ in SettingsHaptics.select() }
    }
}

/// A label with its current value. With `onPress` the whole row is a button and shows a chevron.
struct ValueRow: View {
    let title: String
    var description: String? = nil
    var value: String? = nil
    var onPress: (() -> Void)? = nil

    var body: some View {
        if let onPress {
            Button(action: onPress) {
                HStack(alignment: .top, spacing: 16) {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(title).rowTitleStyle().multilineTextAlignment(.leading)
                        if let description {
                            Text(description).rowDescriptionStyle().multilineTextAlignment(.leading).padding(.top, 3)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if let value, !value.isEmpty { RowValue(text: value) }
                    Image(systemName: "chevron.right")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(Theme.muted)
                        .padding(.top, 2)
                }
                .padding(.vertical, 15)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        } else {
            SettingsRow(title: title, description: description) {
                if let value, !value.isEmpty { RowValue(text: value) }
            }
        }
    }
}

/// A right-aligned value (13.5, ink-secondary), at most 220 wide.
struct RowValue: View {
    let text: String
    var body: some View {
        Text(text).font(Theme.body(13.5)).foregroundStyle(Theme.lede)
            .multilineTextAlignment(.trailing)
            .frame(maxWidth: 220, alignment: .trailing)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The row action button: a glass pill with cyan text; `destructive` is the pink fill with white text.
struct RowButton: View {
    let title: String
    var destructive = false
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(13, weight: .semibold))
                .foregroundStyle(destructive ? Color.white : Theme.cyan)
                .lineLimit(1)
                .padding(.horizontal, 15).padding(.vertical, 8)
                .background {
                    if destructive { Capsule().fill(Theme.pink) } else { Color.clear.settingsGlass(Capsule()) }
                }
                .contentShape(Capsule().inset(by: -6))
        }
        .settingsPress()
        .disabled(disabled)
        .opacity(disabled ? 0.5 : 1)
    }
}

/// A row whose control is one action button.
struct ButtonRow: View {
    let title: String
    var description: String? = nil
    let actionLabel: String
    var destructive = false
    var disabled = false
    let action: () -> Void

    var body: some View {
        SettingsRow(title: title, description: description) {
            RowButton(title: actionLabel, destructive: destructive, disabled: disabled, action: action)
        }
    }
}

// MARK: Segmented control
/// A glass pill of options, one selected (the retention control, Theme, reminders). The selected option is a
/// raised `seg-on` pill.
struct SegmentedControl<T: Hashable>: View {
    let label: String
    let options: [(value: T, label: String)]
    let selection: T?
    var disabled = false
    let onSelect: (T) -> Void

    var body: some View {
        HStack(spacing: 6) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                let on = selection == option.value
                Button {
                    if !on { SettingsHaptics.select(); onSelect(option.value) }
                } label: {
                    Text(option.label)
                        .font(Theme.body(13, weight: .semibold))
                        .foregroundStyle(on ? Theme.foreground : Theme.muted)
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .background(Capsule().fill(on ? Theme.segOn : Color.clear))
                        .contentShape(Capsule().inset(by: -4))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
            }
        }
        .padding(3)
        .settingsGlass(Capsule())
        .opacity(disabled ? 0.5 : 1)
        .allowsHitTesting(!disabled)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(label)
    }
}

// MARK: Radio list
/// A list of choices, one selected, each a row with a pink radio on the right.
struct RadioListRows: View {
    let label: String
    let options: [(value: String, label: String, description: String?)]
    let selection: String?
    let onSelect: (String) -> Void

    var body: some View {
        VStack(spacing: 0) {
            SettingsRule()
            _VariadicRows {
                ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                    let on = selection == option.value
                    Button {
                        if !on { SettingsHaptics.select() }
                        onSelect(option.value)
                    } label: {
                        HStack(spacing: 14) {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(option.label).rowTitleStyle()
                                if let d = option.description {
                                    Text(d).rowDescriptionStyle().padding(.top, 3).multilineTextAlignment(.leading)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            RadioDot(on: on)
                        }
                        .padding(.vertical, 15)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            SettingsRule()
        }
        .accessibilityLabel(label)
    }
}

/// 20 pt circle, 1.5 pt edge; pink fill with a white check when chosen.
struct RadioDot: View {
    let on: Bool
    var body: some View {
        ZStack {
            Circle().strokeBorder(on ? Theme.pink : Theme.glassEdge, lineWidth: 1.5)
            if on {
                Circle().fill(Theme.pink)
                Image(systemName: "checkmark").font(.system(size: 11, weight: .heavy)).foregroundStyle(Color.white)
            }
        }
        .frame(width: 20, height: 20)
    }
}

// MARK: Text input
/// A text field on its own line (the iPhone layout of `InputRow`): 46 pt, radius 13, 14 pt padding, 16 pt text.
struct SettingsTextField: View {
    let placeholder: String
    @Binding var text: String
    var mono = false
    var url = false
    var radius: CGFloat = 13
    var height: CGFloat = 46
    var onSubmit: (() -> Void)? = nil

    var body: some View {
        TextField("", text: $text, prompt: Text(placeholder).foregroundColor(Theme.dim))
            .font(mono ? Theme.mono(13) : Theme.body(16))
            .foregroundStyle(Theme.foreground)
            .textInputAutocapitalization(mono || url ? .never : .sentences)
            .autocorrectionDisabled(mono || url)
            .keyboardType(url ? .URL : .default)
            .submitLabel(.done)
            .onSubmit { onSubmit?() }
            .padding(.horizontal, 14)
            .frame(height: height)
            .settingsGlass(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .accessibilityLabel(placeholder)
    }
}

/// `InputRow` on iPhone: title, description, then the field on its own line.
struct InputRow: View {
    let title: String
    var description: String? = nil
    let placeholder: String
    @Binding var text: String
    var mono = false
    var url = false

    var body: some View {
        SettingsRow(title: title, description: description, control: { EmptyView() }, below: {
            SettingsTextField(placeholder: placeholder, text: $text, mono: mono, url: url).padding(.top, 8)
        })
    }
}

// MARK: Meter / progress
/// A 6 pt bar: track, sunset fill.
struct SettingsMeter: View {
    let fraction: Double
    var fill: AnyShapeStyle = AnyShapeStyle(Theme.sunset)

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.track)
                Capsule().fill(fill).frame(width: proxy.size.width * max(0, min(1, fraction)))
            }
        }
        .frame(height: 6)
        .accessibilityValue("\(Int((max(0, min(1, fraction)) * 100).rounded())) percent")
    }
}

// MARK: Dialog
/// A centred card over a scrim for a choice or a question made from a Settings row
/// (rows/SettingsDialog.tsx): radius 22, a 0.5 pt edge, 22 pt padding, max width 440.
struct SettingsDialogCard<Content: View>: View {
    let title: String
    var description: String? = nil
    var onDismiss: (() -> Void)? = nil
    @ViewBuilder var content: () -> Content

    var body: some View {
        ZStack {
            Theme.scrim.ignoresSafeArea()
                .onTapGesture { onDismiss?() }
                .accessibilityHidden(true)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(title)
                        .font(Theme.body(20, weight: .bold)).tracking(-0.5)
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    if let description {
                        Text(description)
                            .font(Theme.body(14)).lineSpacing(4).foregroundStyle(Theme.lede)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 8)
                    }
                    VStack(alignment: .leading, spacing: 0) { content() }.padding(.top, 16)
                }
                .padding(22)
                .frame(maxWidth: 440, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Theme.background)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 22, style: .continuous)
                        .strokeBorder(Theme.foreground.opacity(0.18), lineWidth: 0.5)
                )
                .shadow(color: Color(hex: 0x0E0D1C, alpha: 0.3), radius: 40, y: 30)
                .padding(.horizontal, 16)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 24)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .accessibilityAddTraits(.isModal)
    }
}

extension View {
    /// Presents a dialog card over this view (which should fill the screen).
    func settingsDialog<D: View>(isPresented: Bool, @ViewBuilder _ dialog: () -> D) -> some View {
        overlay {
            if isPresented {
                dialog().transition(.opacity.combined(with: .offset(y: 8)))
            }
        }
        .animation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.26), value: isPresented)
    }
}

/// "Are you sure?" for an action a Settings row cannot undo (Keep / destructive).
struct SettingsConfirmDialog: View {
    let title: String
    let body_: String
    let confirmLabel: String
    var keepLabel = "Keep"
    let onKeep: () -> Void
    let onConfirm: () -> Void

    var body: some View {
        SettingsDialogCard(title: title, description: body_, onDismiss: onKeep) {
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                RowButton(title: keepLabel, action: onKeep)
                RowButton(title: confirmLabel, destructive: true) { SettingsHaptics.warning(); onConfirm() }
            }
        }
    }
}

// MARK: Swipe back with a custom back button
/// Hiding the system back button switches off the interactive pop gesture; this brings it back for the
/// screen it is attached to (`.background(SwipeBackEnabler())`).
struct SwipeBackEnabler: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> Holder { Holder() }
    func updateUIViewController(_ controller: Holder, context: Context) {}

    final class Holder: UIViewController, UIGestureRecognizerDelegate {
        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            navigationController?.interactivePopGestureRecognizer?.delegate = self
            navigationController?.interactivePopGestureRecognizer?.isEnabled = true
        }

        func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            (navigationController?.viewControllers.count ?? 0) > 1
        }
    }
}
