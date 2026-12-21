## desktop

- **Fix macOS SDL3 event wakeup race and HDR display state updates.** The bundled macOS SDL3 build now applies the event-wakeup-race and display-HDR-state patches so incoming VideoToolbox frames cannot miss a wakeup and stall the render loop until its idle timeout, and macOS display HDR changes stay reflected immediately (#420).
