import Charts
import SwiftUI

/// A fenced `chart` block, as the desktop's `ChartBlock.svelte` draws it: bars or lines from
/// zero to a round top, a legend for more than one series, a tap for the values at a label, and
/// the numbers as a table on request.
struct ChartBlockView: View {
    let spec: ChartSpec
    @Environment(\.theme) private var theme
    @State private var showTable = false
    @State private var selected: String?

    private var ticks: [Double] {
        ChartSpec.ticks(max: spec.series.flatMap(\.values).max() ?? 0)
    }

    /// Labels can repeat, so the x axis is keyed by position and shows the label.
    private func key(_ index: Int) -> String { "\(index)" }

    private func label(forKey key: String) -> String {
        Int(key).flatMap { spec.labels.indices.contains($0) ? spec.labels[$0] : nil } ?? key
    }

    var body: some View {
        BlockCard {
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .firstTextBaseline) {
                    if let title = spec.title {
                        Text(title)
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(2)
                    }
                    Spacer(minLength: 8)
                    Button(showTable ? "Chart" : "Table") {
                        showTable.toggle()
                        selected = nil
                    }
                    .font(.footnote.weight(.medium))
                    .accessibilityHint(showTable ? "Shows the chart" : "Shows the numbers as a table")
                }
                if showTable {
                    table
                } else {
                    if spec.series.count > 1 { legend }
                    chart
                }
            }
        }
    }

    /// The square of a series' colour, beside its name.
    private func swatch(_ series: Int) -> some View {
        RoundedRectangle(cornerRadius: 2)
            .fill(ChartPalette.color(series))
            .frame(width: 8, height: 8)
    }

    /// A series' value at a label, or zero where it has none.
    private func valueText(_ row: ChartSpec.Series, at index: Int) -> some View {
        Text((row.values.indices.contains(index) ? row.values[index] : 0).formatted())
            .monospacedDigit()
    }

    private var legend: some View {
        FlowLayout(spacing: 12, lineSpacing: 6) {
            ForEach(Array(spec.series.enumerated()), id: \.offset) { index, row in
                HStack(spacing: 6) {
                    swatch(index)
                    Text(row.name)
                        .font(.caption)
                        .foregroundStyle(theme.secondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var chart: some View {
        Chart {
            ForEach(Array(spec.series.enumerated()), id: \.offset) { series, row in
                ForEach(Array(row.values.enumerated()), id: \.offset) { index, value in
                    // Bars start at zero, as on the desktop; a negative value draws as none.
                    let shown = max(value, 0)
                    switch spec.type {
                    case .bar:
                        BarMark(
                            x: .value("Label", key(index)),
                            y: .value("Value", shown),
                            width: .ratio(0.7)
                        )
                        .foregroundStyle(ChartPalette.color(series))
                        .position(by: .value("Series", "\(series)"))
                        .cornerRadius(4)
                    case .line:
                        LineMark(
                            x: .value("Label", key(index)),
                            y: .value("Value", shown),
                            series: .value("Series", "\(series)")
                        )
                        .foregroundStyle(ChartPalette.color(series))
                        .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                        if spec.labels.count == 1 || selected == key(index) {
                            PointMark(x: .value("Label", key(index)), y: .value("Value", shown))
                                .foregroundStyle(ChartPalette.color(series))
                                .symbolSize(50)
                        }
                    }
                }
            }
            if let selected {
                RuleMark(x: .value("Label", selected))
                    .foregroundStyle(Color.secondary.opacity(0.25))
                    .lineStyle(StrokeStyle(lineWidth: 1))
                    .zIndex(-1)
                    .annotation(position: .top, spacing: 4, overflowResolution: .init(x: .fit(to: .chart), y: .fit(to: .chart))) {
                        tip(for: selected)
                    }
            }
        }
        .chartYScale(domain: 0 ... (ticks.last ?? 1))
        .chartYAxis {
            AxisMarks(position: .leading, values: ticks) { value in
                AxisGridLine()
                AxisValueLabel {
                    if let number = value.as(Double.self) { Text(number.formatted()) }
                }
            }
        }
        .chartXAxis {
            AxisMarks(values: spec.labels.indices.map(key)) { value in
                AxisValueLabel(collisionResolution: .greedy) {
                    if let key = value.as(String.self) { Text(label(forKey: key)) }
                }
            }
        }
        .chartXSelection(value: $selected)
        .chartLegend(.hidden)
        .frame(height: 220)
        .accessibilityLabel(spec.title ?? "Chart")
    }

    private func tip(for key: String) -> some View {
        let index = Int(key) ?? 0
        return VStack(alignment: .leading, spacing: 3) {
            Text(label(forKey: key))
                .font(.caption.weight(.semibold))
            ForEach(Array(spec.series.enumerated()), id: \.offset) { series, row in
                HStack(spacing: 6) {
                    swatch(series)
                    if !row.name.isEmpty {
                        Text(row.name).foregroundStyle(theme.secondary)
                    }
                    Spacer(minLength: 12)
                    valueText(row, at: index)
                }
                .font(.caption)
            }
        }
        .padding(8)
        .frame(minWidth: 110)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color(uiColor: .separator))
        }
    }

    private var table: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 8) {
                GridRow {
                    Text("")
                    ForEach(Array(spec.series.enumerated()), id: \.offset) { _, row in
                        Text(row.name)
                            .fontWeight(.semibold)
                            .gridColumnAlignment(.trailing)
                    }
                }
                Divider()
                ForEach(Array(spec.labels.enumerated()), id: \.offset) { index, label in
                    GridRow {
                        Text(label)
                        ForEach(Array(spec.series.enumerated()), id: \.offset) { _, row in
                            valueText(row, at: index)
                        }
                    }
                }
            }
            .font(.footnote)
            .textSelection(.enabled)
        }
    }
}

/// Lays its children out in rows, wrapping to the next when one is full.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8
    var lineSpacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let width = rows.map(\.width).max() ?? 0
        let height = rows.map(\.height).reduce(0, +) + lineSpacing * CGFloat(max(rows.count - 1, 0))
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
            y += row.height + lineSpacing
        }
    }

    private struct Row {
        var items: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var row = Row()
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            let next = row.items.isEmpty ? size.width : row.width + spacing + size.width
            if !row.items.isEmpty, next > width {
                rows.append(row)
                row = Row()
            }
            row.width = row.items.isEmpty ? size.width : row.width + spacing + size.width
            row.height = max(row.height, size.height)
            row.items.append(index)
        }
        if !row.items.isEmpty { rows.append(row) }
        return rows
    }
}
