#let data = json("data.json")

// Amounts are whole cents, so that sums are exact.
#let money(cents) = {
  let digits = str(calc.abs(cents))
  while digits.len() < 3 { digits = "0" + digits }
  let whole = digits.slice(0, -2)
  let groups = ()
  while whole.len() > 3 {
    groups.insert(0, whole.slice(-3))
    whole = whole.slice(0, -3)
  }
  groups.insert(0, whole)
  if cents < 0 { sym.minus }
  groups.join(",") + "." + digits.slice(-2) + " " + data.currency
}

#let party(title, p) = [
  #text(size: 9pt, fill: luma(100), title) \
  *#p.name* \
  #p.address \
  VAT #p.vat
]

#let subtotal = data.lines.map(l => l.quantity * l.unit_cents).sum(default: 0)
#let vat = calc.round(subtotal * data.vat_percent / 100)

#set document(title: "Invoice " + data.number, author: data.seller.name)
#set page(paper: "a4", margin: 2.2cm, footer: context align(center, text(size: 9pt, fill: luma(100))[
  Invoice #data.number, page #counter(page).display("1 of 1", both: true)
]))
#set text(size: 11pt)

#grid(columns: (1fr, auto),
  [
    #text(size: 22pt, weight: "bold")[Invoice #data.number]

    Date: #data.date \
    Due: #data.due
  ],
  image("logo.svg", width: 1.8cm, alt: "Logo"),
)

#v(8mm)
#grid(columns: (1fr, 1fr), party("From", data.seller), party("To", data.customer))
#v(8mm)

#table(
  columns: (1fr, auto, auto, auto),
  align: (left, right, right, right),
  stroke: none,
  inset: (x: 4pt, y: 6pt),
  table.header([*Item*], [*Quantity*], [*Unit price*], [*Amount*]),
  table.hline(stroke: 0.8pt),
  ..data.lines.map(l => (l.name, str(l.quantity), money(l.unit_cents), money(l.quantity * l.unit_cents))).flatten(),
  table.hline(stroke: 0.4pt),
  table.cell(colspan: 3)[Subtotal], money(subtotal),
  table.cell(colspan: 3)[VAT #data.vat_percent%], money(vat),
  table.cell(colspan: 3)[*Total*], strong(money(subtotal + vat)),
)

#v(8mm)
#data.note
