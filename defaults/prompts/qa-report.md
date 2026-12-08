## Report
Do not change the code and do not commit. Only check and report.

A finding is a blocker only when one of these is true, and you can show the evidence:
- A requirement or acceptance criterion of the ticket is not met.
- The change causes a bug or a regression.
- The tests fail.
Everything else is minor: style, naming, edge cases that the ticket does not ask for, problems that were there before the change, tests that would be nice to have, and work that needs something outside the repository (data, access, another team). Minor findings do not send the work back.

Report `pass` when there is no blocker. Write each finding as one concrete sentence that the developer can act on, with its evidence. Set `reviewed_commit` to the SHA of the branch head that you reviewed.
