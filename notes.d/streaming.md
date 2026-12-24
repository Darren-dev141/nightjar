## en
- Nightjar does less work on the receiving thread when new packets arrive for the same picture.
## desktop
- When several pictures arrive together, Nightjar now releases the older ones outside the queue lock so the decoder can keep adding pictures.
