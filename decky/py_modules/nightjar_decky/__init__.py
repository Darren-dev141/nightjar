"""Nightjar's Decky Loader plugin backend.

`nightjar.py` asks the installed Nightjar in JSON, `copies.py` finds, installs and updates it, and
`steam.py` keeps the Steam shortcuts the plugin made. The plugin knows nothing of pairing, PCs or
their protocol: that is Nightjar's.

Architectural reference: punktfunk/punktfunk (clients/decky, MIT/Apache-2.0).
"""
