package com.limelight.binding.input.keyboard;

/**
 * Which optional key groups the on-screen PC keyboard shows. Letters, modifiers, Tab, Caps, Enter, Backspace,
 * Space and Esc are always there. The iPhone and desktop keyboard follows the same rule (pc_keyboard.rs):
 * <ul>
 *   <li>Without the function keys, Esc takes the left end of the number row, as on a compact keyboard.
 *   <li>Without the number row, Backspace takes the right end of the bottom letter row, as on a phone keyboard.
 *   <li>Without both, Esc takes the left end of the Space row, so that no letter gets smaller for it.
 * </ul>
 */
public final class PcKeyGroups {
    public enum Group { FUNCTION, NUMBERS, NAVIGATION }

    public static final PcKeyGroups ALL = new PcKeyGroups(true, true, true);

    public final boolean function, numbers, navigation;

    public PcKeyGroups(boolean function, boolean numbers, boolean navigation) {
        this.function = function;
        this.numbers = numbers;
        this.navigation = navigation;
    }

    public boolean shows(Group group) {
        switch (group) {
            case FUNCTION: return function;
            case NUMBERS: return numbers;
            default: return navigation;
        }
    }

    public PcKeyGroups toggled(Group group) {
        return new PcKeyGroups(function ^ group == Group.FUNCTION, numbers ^ group == Group.NUMBERS,
                navigation ^ group == Group.NAVIGATION);
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof PcKeyGroups && other.hashCode() == hashCode();
    }

    /** One bit per group, so it is also the index of the combination. */
    @Override
    public int hashCode() {
        return (function ? 1 : 0) | (numbers ? 2 : 0) | (navigation ? 4 : 0);
    }

    @Override
    public String toString() {
        return "function=" + function + " numbers=" + numbers + " navigation=" + navigation;
    }
}
