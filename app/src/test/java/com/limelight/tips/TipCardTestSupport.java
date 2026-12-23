package com.limelight.tips;

import org.json.JSONObject;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

/** Puts a stream tip on a page, for the tests of the pages it stands on. */
public final class TipCardTestSupport {
    private TipCardTestSupport() {
    }

    /** The card says that 40 Mbps is set for {@code pcName}: "Undo" and "OK". */
    public static void say(TipCard card, String pcName) throws Exception {
        TipCalls.Arg made = new TipCalls.Arg(new JSONObject().put("is", "kbps").put("value", 40_000));
        ReflectionHelpers.callInstanceMethod(card, "say",
                ClassParameter.from(StreamTips.Shown.class, StreamTips.Shown.made(made, null, pcName)));
    }
}
