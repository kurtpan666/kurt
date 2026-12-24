import AppKit
import KurtKit
import SwiftUI

/// Something to show on a line: an error, a warning, a note.
struct Mark: Equatable {
    let line: Int
    let severity: String
    let message: String

    var color: NSColor {
        switch severity {
        case "error": return Palette.bad
        case "warning": return Palette.warn
        default: return Palette.accent
        }
    }
}

/// What a document holds on to of its editor: the text, the cursor, the
/// marks; and what the editor tells it.
@MainActor
final class EditorController: NSObject, NSTextViewDelegate, NSLayoutManagerDelegate {
    private(set) var textView: KurtTextView?
    private var initialText: String
    let ext: String
    var onChange: ((String) -> Void)?
    var onCursorLine: ((Int) -> Void)?
    /// Completions for LaTeX: labels, citation keys and macros.
    var completions: (_ kind: CompletionKind, _ prefix: String) -> [String] = { _, _ in [] }
    private var marks: [Mark] = []
    private let highlighter: Highlighter
    private var highlightPending = false
    /// The mark of the line the cursor is on, for the status line.
    var cursorMark: ((Mark?) -> Void)?
    private var lastLine = 0
    /// Whether the editor is on screen, with its cursor where it belongs.
    private(set) var ready = false
    private var waiting: [() -> Void] = []

    init(text: String, ext: String) {
        initialText = text
        self.ext = ext
        highlighter = Highlighter.forExtension(ext)
        super.init()
        NotificationCenter.default.addObserver(self, selector: #selector(resize), name: TextSize.changed, object: nil)
    }

    var text: String { textView?.string ?? initialText }

    /// The 1-based line of the cursor.
    var line: Int {
        guard let tv = textView else { return 1 }
        return lineOf(location: tv.selectedRange().location, in: tv.string as NSString)
    }

    func lineOf(location: Int, in s: NSString) -> Int {
        var n = 1
        var i = 0
        let end = min(location, s.length)
        while i < end {
            let r = s.range(of: "\n", options: [], range: NSRange(location: i, length: end - i))
            if r.location == NSNotFound { break }
            n += 1
            i = r.location + 1
        }
        return n
    }

    func rangeOf(line: Int) -> NSRange? {
        guard let tv = textView else { return nil }
        let s = tv.string as NSString
        var current = 1
        var start = 0
        while current < line {
            let r = s.range(of: "\n", options: [], range: NSRange(location: start, length: s.length - start))
            if r.location == NSNotFound { return nil }
            start = r.location + 1
            current += 1
        }
        return s.lineRange(for: NSRange(location: min(start, s.length), length: 0))
    }

    /// Whether a character is being composed, as with an input method.
    var composing: Bool { textView?.hasMarkedText() ?? false }

    /// Makes the changes of another program. The cursor stays where it is in
    /// the text, and so do the lines on screen.
    func apply(_ edits: [TextEdit]) {
        guard let tv = textView else {
            initialText = TextEdit.apply(edits, to: initialText)
            onChange?(initialText)
            return
        }
        let sel = tv.selectedRange()
        let from = TextEdit.moved(sel.location, by: edits)
        let to = TextEdit.moved(NSMaxRange(sel), by: edits)
        tv.steady(moved: { TextEdit.moved($0, by: edits) }) {
            tv.change(edits, selecting: NSRange(location: from, length: max(0, to - from)), named: "Change by Another Program")
        }
    }

    func goto(line: Int, select: Bool = true) {
        guard let tv = textView, let r = rangeOf(line: line) else { return }
        tv.window?.makeFirstResponder(tv)
        tv.setSelectedRange(NSRange(location: r.location, length: 0))
        tv.scrollRangeToVisible(r)
        if select { tv.showFindIndicator(for: NSRange(location: r.location, length: max(0, r.length - 1))) }
    }

    func setMarks(_ marks: [Mark]) {
        guard marks != self.marks else { return }
        self.marks = marks
        textView?.marks = marks
        (textView?.enclosingScrollView?.verticalRulerView as? LineNumberRuler)?.marks = marks
        textView?.enclosingScrollView?.verticalRulerView?.needsDisplay = true
        textView?.needsDisplay = true
        cursorMark?(marks.first { $0.line == line })
    }

    func focus() {
        if let tv = textView { tv.window?.makeFirstResponder(tv) }
    }

    /// Whether what is typed goes to it.
    var hasKeys: Bool { textView.map { $0.window?.firstResponder === $0 } ?? false }

    /// Shows the field to search the text, or to replace something in it.
    func find(replacing: Bool) {
        focus()
        textView?.find(replacing ? .showReplaceInterface : .showFindInterface)
    }

    /// Whether something else is shown in its place. Nothing is typed into it
    /// then, and the pointer over it is not that of a text.
    var covered = false {
        didSet {
            guard covered != oldValue, let scroll = textView?.enclosingScrollView else { return }
            scroll.isHidden = covered
            if !covered { focus() }
        }
    }

    /// Where the cursor is, in UTF-16 units.
    var location: Int { textView?.selectedRange().location ?? 0 }

    /// Runs `work` once the editor is on screen.
    func whenReady(_ work: @escaping () -> Void) {
        if ready { work() } else { waiting.append(work) }
    }

    /// Called once the view is made: waits until it has its place in the
    /// window, without which nothing can be scrolled to.
    func appeared(tries: Int = 30) {
        guard let tv = textView, !ready else { return }
        if tries > 0, tv.window == nil || tv.visibleRect.width < 20 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) { [weak self] in self?.appeared(tries: tries - 1) }
            return
        }
        focus()
        ready = true
        let work = waiting
        waiting = []
        for w in work { w() }
    }

    /// Puts the cursor back where it was, in the middle of the view.
    func place(at location: Int) {
        guard let tv = textView, let lm = tv.layoutManager, let tc = tv.textContainer else { return }
        let s = tv.string as NSString
        let spot = NSRange(location: min(max(0, location), s.length), length: 0)
        tv.setSelectedRange(spot)
        let line = s.lineRange(for: spot)
        guard line.length > 0 else {
            tv.scrollRangeToVisible(spot)
            return
        }
        let glyphs = lm.glyphRange(forCharacterRange: line, actualCharacterRange: nil)
        let box = lm.boundingRect(forGlyphRange: glyphs, in: tc)
        tv.scroll(NSPoint(x: 0, y: max(0, box.midY + tv.textContainerOrigin.y - tv.visibleRect.height / 2)))
    }

    enum Cited { case placed, already, nowhere }

    /// Cites `key` at the cursor and puts in the lines the document still
    /// needs for it: one change, undone in one step.
    func cite(_ key: String, lines: [Citing.Line]) -> Cited {
        guard let tv = textView else { return .nowhere }
        let source = tv.string
        let at = NSMaxRange(tv.selectedRange())
        var pieces: [TextEdit] = []
        var outcome = Cited.nowhere
        var cursor = at
        if Citing.accepts(at, in: source) {
            let c = Citing.insertion(of: key, at: at, in: source)
            outcome = c.text.isEmpty ? .already : .placed
            cursor = c.cursor
            if !c.text.isEmpty { pieces.append(TextEdit(at: c.at, text: c.text)) }
        }
        for l in lines {
            let start = rangeOf(line: l.line).map { $0.location + l.column } ?? (source as NSString).length
            // At the same place, the citation ends the line before.
            if l.column == 0, let i = pieces.firstIndex(where: { $0.at == start }) {
                pieces[i] = TextEdit(at: start, text: pieces[i].text + "\n" + l.text)
            } else {
                pieces.append(TextEdit(at: start, text: l.text))
                if start < at { cursor += (l.text as NSString).length }
            }
        }
        tv.change(pieces.sorted { $0.at < $1.at }, selecting: NSRange(location: cursor, length: 0), named: "Citation")
        tv.scrollRangeToVisible(tv.selectedRange())
        focus()
        return outcome
    }

    // MARK: - Making the view

    func makeView() -> NSScrollView {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        layout.delegate = self
        storage.addLayoutManager(layout)
        let container = NSTextContainer(size: NSSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        let tv = KurtTextView(frame: .zero, textContainer: container)
        tv.controller = self
        tv.minSize = NSSize(width: 0, height: 0)
        tv.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        tv.isVerticallyResizable = true
        tv.isHorizontallyResizable = false
        tv.autoresizingMask = [.width]
        tv.isRichText = false
        tv.importsGraphics = false
        tv.allowsUndo = true
        tv.usesFindBar = true
        tv.isIncrementalSearchingEnabled = true
        tv.isAutomaticQuoteSubstitutionEnabled = false
        tv.isAutomaticDashSubstitutionEnabled = false
        tv.isAutomaticTextReplacementEnabled = false
        tv.isAutomaticSpellingCorrectionEnabled = false
        tv.isContinuousSpellCheckingEnabled = false
        tv.smartInsertDeleteEnabled = false
        tv.textContainerInset = NSSize(width: 10, height: 14)
        tv.backgroundColor = Palette.paper
        tv.insertionPointColor = Palette.accent
        tv.selectedTextAttributes = [.backgroundColor: Palette.accentSoft]
        tv.string = initialText
        letters = Letters(scale: TextSize.scale)
        letters.set(tv)
        tv.delegate = self
        textView = tv

        let scroll = NSScrollView()
        scroll.documentView = tv
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = true
        scroll.backgroundColor = Palette.paper
        let ruler = LineNumberRuler(textView: tv)
        scroll.verticalRulerView = ruler
        scroll.hasVerticalRuler = true
        scroll.rulersVisible = true
        highlightAll()
        return scroll
    }

    /// How the text is set. Every line is as high as the others, in whole
    /// points, whatever fonts its letters come from, and the letters stand in
    /// its middle: what hangs below them stays within the line and is not cut
    /// when only the next line is drawn again.
    @MainActor
    private struct Letters {
        let font: NSFont
        let italic: NSFont
        let height: CGFloat
        let baseline: CGFloat

        init(scale: Double) {
            font = Fonts.mono((26 * scale).rounded() / 2)
            italic = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask)
            let letters = font.ascender - font.descender
            height = (letters * 1.2).rounded(.up)
            baseline = ((height - letters) / 2 + font.ascender).rounded()
        }

        func set(_ tv: NSTextView) {
            let lines = NSMutableParagraphStyle()
            lines.minimumLineHeight = height
            lines.maximumLineHeight = height
            let all: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: Palette.ink, .paragraphStyle: lines]
            tv.font = font
            tv.defaultParagraphStyle = lines
            tv.typingAttributes = all
            tv.textStorage?.setAttributes(all, range: NSRange(location: 0, length: tv.textStorage?.length ?? 0))
        }
    }

    private var letters = Letters(scale: 1)

    /// The person wants the text larger or smaller. The line with the cursor
    /// stays where it is.
    @objc private func resize() {
        guard let tv = textView else { return }
        letters = Letters(scale: TextSize.scale)
        tv.steady(moved: { $0 }) { letters.set(tv) }
        (tv.enclosingScrollView?.verticalRulerView as? LineNumberRuler)?.resize()
        highlightAll()
    }

    func layoutManager(
        _ layoutManager: NSLayoutManager,
        shouldSetLineFragmentRect lineFragmentRect: UnsafeMutablePointer<NSRect>,
        lineFragmentUsedRect: UnsafeMutablePointer<NSRect>,
        baselineOffset: UnsafeMutablePointer<CGFloat>,
        in textContainer: NSTextContainer,
        forGlyphRange glyphRange: NSRange
    ) -> Bool {
        lineFragmentRect.pointee.size.height = letters.height
        lineFragmentUsedRect.pointee.size.height = letters.height
        baselineOffset.pointee = letters.baseline
        return true
    }

    func highlightAll() {
        guard let tv = textView, let lm = tv.layoutManager else { return }
        let s = tv.string as NSString
        highlighter.apply(to: lm, text: s, range: NSRange(location: 0, length: s.length), italic: letters.italic)
    }

    private func scheduleHighlight() {
        guard !highlightPending else { return }
        highlightPending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) { [weak self] in
            self?.highlightPending = false
            self?.highlightAll()
        }
    }

    // MARK: - NSTextViewDelegate

    func textDidChange(_ notification: Notification) {
        scheduleHighlight()
        textView?.enclosingScrollView?.verticalRulerView?.needsDisplay = true
        onChange?(text)
        if ext == "tex", let tv = textView { tv.completeIfInArgument() }
    }

    func textViewDidChangeSelection(_ notification: Notification) {
        let l = line
        guard l != lastLine else { return }
        lastLine = l
        onCursorLine?(l)
        cursorMark?(marks.first { $0.line == l })
        textView?.enclosingScrollView?.verticalRulerView?.needsDisplay = true
    }

    func textView(_ textView: NSTextView, completions words: [String], forPartialWordRange charRange: NSRange, indexOfSelectedItem index: UnsafeMutablePointer<Int>?) -> [String] {
        guard let tv = textView as? KurtTextView else { return words }
        let s = tv.string as NSString
        let prefix = s.substring(with: charRange)
        let kind = tv.completionKind(at: charRange.location)
        guard let kind else { return words }
        return Citing.completions(of: prefix, in: completions(kind, prefix))
    }
}

enum CompletionKind {
    case label, citation, macro
}

final class KurtTextView: NSTextView {
    weak var controller: EditorController?
    var marks: [Mark] = []

    /// Lines with a mark get a soft band of its colour.
    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard let lm = layoutManager, let tc = textContainer, let controller, !marks.isEmpty else { return }
        for m in marks {
            guard let r = controller.rangeOf(line: m.line) else { continue }
            let glyphs = lm.glyphRange(forCharacterRange: r, actualCharacterRange: nil)
            var box = lm.boundingRect(forGlyphRange: glyphs, in: tc)
            box.origin.x = 0
            box.size.width = bounds.width
            box = box.offsetBy(dx: 0, dy: textContainerOrigin.y)
            guard box.intersects(rect) else { continue }
            m.color.withAlphaComponent(0.09).setFill()
            box.fill()
        }
    }

    /// Completion runs back to the opening brace or comma of an argument,
    /// or to the backslash of a macro.
    override var rangeForUserCompletion: NSRange {
        let s = string as NSString
        let sel = selectedRange()
        var i = sel.location
        while i > 0 {
            let c = s.character(at: i - 1)
            if c == 0x7B /* { */ || c == 0x2C /* , */ || c == 0x5C /* \ */ || c == 0x20 || c == 0x0A { break }
            i -= 1
        }
        return NSRange(location: i, length: sel.location - i)
    }

    func completionKind(at location: Int) -> CompletionKind? {
        let s = string as NSString
        guard location > 0 else { return nil }
        let start = max(0, location - 80)
        let before = s.substring(with: NSRange(location: start, length: location - start))
        if before.hasSuffix("\\") { return .macro }
        if before.range(of: #"\\(?:ref|eqref|cref|Cref|autoref|pageref|vref)\{[^}]*$"#, options: .regularExpression) != nil { return .label }
        if before.range(of: #"\\(?:cite[a-zA-Z]*|nocite)\*?(?:\[[^\]]*\])*\{[^}]*$"#, options: .regularExpression) != nil { return .citation }
        return nil
    }

    /// Offers labels and keys as soon as the brace of `\ref{` or `\cite{` is typed.
    func completeIfInArgument() {
        let s = string as NSString
        let loc = selectedRange().location
        guard loc > 0, selectedRange().length == 0 else { return }
        let last = s.character(at: loc - 1)
        guard last == 0x7B || last == 0x2C else { return }
        if let kind = completionKind(at: loc), kind != .macro {
            DispatchQueue.main.async { [weak self] in self?.complete(nil) }
        }
    }

    /// How far down the text the line with `character` begins.
    func top(of character: Int) -> CGFloat {
        guard let lm = layoutManager, let length = textStorage?.length, length > 0 else { return 0 }
        let glyph = lm.glyphIndexForCharacter(at: min(character, length - 1))
        return lm.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY
    }

    /// Does `work`, which moves the lines, and scrolls so that the line with
    /// the cursor is where it was on screen, or the first one when the cursor
    /// is out of sight. `moved` says where a character is afterwards.
    func steady(moved: (Int) -> Int, _ work: () -> Void) {
        guard let lm = layoutManager, let tc = textContainer else { return work() }
        let origin = textContainerOrigin
        let y = visibleRect.minY
        let glyphs = lm.glyphRange(forBoundingRect: visibleRect.offsetBy(dx: -origin.x, dy: -origin.y), in: tc)
        let seen = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        let cursor = selectedRange().location
        let character = cursor >= seen.location && cursor <= NSMaxRange(seen) ? cursor : seen.location
        let before = top(of: character)
        work()
        let target = max(0, y + top(of: moved(character)) - before)
        guard abs(target - visibleRect.minY) > 0.5 else { return }
        // The view is only as high as the text that has been laid out.
        if target + visibleRect.height > frame.height {
            lm.ensureLayout(for: tc)
            sizeToFit()
        }
        scroll(NSPoint(x: visibleRect.minX, y: target))
    }

    /// When the view gets narrower or wider, its lines break anew.
    override func setFrameSize(_ newSize: NSSize) {
        if newSize.width != frame.width, visibleRect.minY > 0 {
            steady(moved: { $0 }) { super.setFrameSize(newSize) }
        } else {
            super.setFrameSize(newSize)
        }
    }

    /// Makes changes in several places as one, which is undone in one step,
    /// apart from what was typed before it and after it.
    func change(_ edits: [TextEdit], selecting selection: NSRange, named name: String) {
        guard !edits.isEmpty, let storage = textStorage else { return }
        breakUndoCoalescing()
        let ranges = edits.map { NSValue(range: NSRange(location: $0.at, length: $0.length)) }
        guard shouldChangeText(inRanges: ranges, replacementStrings: edits.map { $0.text }) else { return }
        storage.beginEditing()
        for e in edits.reversed() {
            storage.replaceCharacters(in: NSRange(location: e.at, length: e.length), with: NSAttributedString(string: e.text, attributes: typingAttributes))
        }
        storage.endEditing()
        let start = min(selection.location, storage.length)
        setSelectedRange(NSRange(location: start, length: min(selection.length, storage.length - start)))
        didChangeText()
        undoManager?.setActionName(name)
        breakUndoCoalescing()
        NSApp.endUndoStep()
    }

    func find(_ action: NSTextFinder.Action) {
        // The action is asked of what sends it.
        let sender = NSMenuItem()
        sender.tag = action.rawValue
        performTextFinderAction(sender)
    }

    /// While the field of the search is there, ⌘G goes to the next place, as
    /// everywhere on a Mac, and not to the atlas.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if enclosingScrollView?.isFindBarVisible == true, event.charactersIgnoringModifiers?.lowercased() == "g" {
            switch event.modifierFlags.intersection([.command, .shift, .option, .control]) {
            case .command:
                find(.nextMatch)
                return true
            case [.command, .shift]:
                find(.previousMatch)
                return true
            default:
                break
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func keyDown(with event: NSEvent) {
        // Tab inserts two spaces in sources; with a selection it indents.
        if event.keyCode == 48, event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty, selectedRange().length == 0 {
            insertText("  ", replacementRange: selectedRange())
            return
        }
        super.keyDown(with: event)
    }
}

extension NSApplication {
    /// AppKit ends what one undo takes back after each event. A change that
    /// comes without one, as from another program, is given an event here: it
    /// would be undone together with what is typed next. The undo manager
    /// must not be told to end it. It would take the group for open still,
    /// and throw at the next change.
    func endUndoStep() {
        let event = NSEvent.otherEvent(
            with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: 0, context: nil, subtype: 0, data1: 0, data2: 0
        )
        if let event { postEvent(event, atStart: true) }
    }
}

/// Line numbers, with a dot of colour on lines that carry a mark.
final class LineNumberRuler: NSRulerView {
    weak var textView: NSTextView?
    var marks: [Mark] = []

    init(textView: NSTextView) {
        self.textView = textView
        super.init(scrollView: textView.enclosingScrollView, orientation: .verticalRuler)
        clientView = textView
        resize()
        NotificationCenter.default.addObserver(self, selector: #selector(redraw), name: NSView.boundsDidChangeNotification, object: nil)
    }

    required init(coder: NSCoder) { fatalError("not used") }

    @objc private func redraw() { needsDisplay = true }

    /// The numbers are as large as the text, in proportion.
    func resize() {
        ruleThickness = (46 * max(1, TextSize.scale)).rounded()
        needsDisplay = true
    }

    override var isFlipped: Bool { true }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        Palette.paper.setFill()
        bounds.fill()
        guard let tv = textView, let lm = tv.layoutManager, let tc = tv.textContainer else { return }
        let s = tv.string as NSString
        let visible = tv.visibleRect
        let glyphs = lm.glyphRange(forBoundingRect: visible, in: tc)
        let chars = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        // The number of the first visible line.
        var line = 1
        var i = 0
        while i < chars.location {
            let r = s.range(of: "\n", options: [], range: NSRange(location: i, length: chars.location - i))
            if r.location == NSNotFound { break }
            line += 1
            i = r.location + 1
        }
        let cursor = (tv.delegate as? EditorController)?.line ?? 0
        let font = NSFont.monospacedDigitSystemFont(ofSize: 10.5 * TextSize.scale, weight: .regular)
        let byLine = Dictionary(marks.map { ($0.line, $0) }, uniquingKeysWith: { a, b in a.severity == "error" ? a : b })
        var index = chars.location
        let relative = convert(NSPoint.zero, from: tv)
        while index <= NSMaxRange(chars) && index <= s.length {
            let lineRange = s.lineRange(for: NSRange(location: min(index, s.length), length: 0))
            let glyph = lm.glyphIndexForCharacter(at: min(lineRange.location, max(0, s.length - 1)))
            var box = s.length == 0 ? NSRect(x: 0, y: 0, width: 0, height: 16) : lm.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            box.origin.y += tv.textContainerOrigin.y + relative.y
            let color = line == cursor ? Palette.ink : Palette.faint
            let label = "\(line)" as NSString
            let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
            let size = label.size(withAttributes: attrs)
            label.draw(at: NSPoint(x: ruleThickness - size.width - 10, y: box.minY + (box.height - size.height) / 2), withAttributes: attrs)
            if let m = byLine[line] {
                m.color.setFill()
                NSBezierPath(ovalIn: NSRect(x: 6, y: box.minY + box.height / 2 - 3.5, width: 7, height: 7)).fill()
            }
            if NSMaxRange(lineRange) >= s.length || lineRange.length == 0 { break }
            index = NSMaxRange(lineRange)
            line += 1
            if box.minY > visible.maxY + relative.y { break }
        }
    }
}

/// The editor in SwiftUI, with the message of the line under the cursor.
struct SourceEditor: View {
    let controller: EditorController
    @State private var mark: Mark?

    var body: some View {
        VStack(spacing: 0) {
            EditorRepresentable(controller: controller)
            if let mark {
                HStack(spacing: 8) {
                    Circle().fill(Color(nsColor: mark.color)).frame(width: 7, height: 7)
                    Text("Line \(mark.line): \(mark.message)")
                        .font(.system(size: 11.5))
                        .lineLimit(2)
                        .textSelection(.enabled)
                    Spacer()
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(Color(nsColor: mark.color).opacity(0.1))
            }
        }
        .onAppear { controller.cursorMark = { m in mark = m } }
    }
}

private struct EditorRepresentable: NSViewRepresentable {
    let controller: EditorController

    func makeNSView(context: Context) -> NSScrollView {
        let v = controller.makeView()
        DispatchQueue.main.async { controller.appeared() }
        return v
    }

    func updateNSView(_ nsView: NSScrollView, context: Context) {}
}
