# ADMX schemas

Microsoft's XML schemas for ADMX and ADML files, from Appendix B of
[[MS-GPREG]: Registry Policy Message Syntax](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-gpreg/6e10478a-e9e6-4fdc-a1f6-bdd9bd7f2209):
7.1 (`BaseTypes.xsd`), 7.2 (`PolicyDefinitions.xsd`) and 7.3 (`PolicyDefinitionFiles.xsd`).
Microsoft's notice for its Open Specifications lets implementations distribute their schemas, with
or without modification.

On Windows, `cargo xtask check codegen` validates the ADMX and ADML files in `policy/` against
them, as the Group Policy editor would read them.

Two changes from the published text:

- The pages wrap lines in the middle of words, so the files were joined back together.
- The target namespace is `http://schemas.microsoft.com/GroupPolicy/2006/07/PolicyDefinitions`, the
  one every ADMX and ADML file uses, in place of the published
  `http://www.microsoft.com/GroupPolicy/PolicyDefinitions`.

The Group Policy editor accepts a little that these schemas refuse: some of Windows' own templates
fail them. Ours pass.
