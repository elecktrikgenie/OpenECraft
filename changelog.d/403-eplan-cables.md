- **EPLAN project export: cables:** the cable definition lines of an `.epj` export are imported:
  a `SPECIAL/4` function with a line across wires becomes a cable definition, so the wires it
  crosses become the cores of its cable, which its designation names (`-W1`); a line without a
  length stays a connection marker; potentials and the panel layout follow in later steps (#403).
