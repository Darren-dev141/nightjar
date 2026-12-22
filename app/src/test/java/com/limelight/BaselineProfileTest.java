/** The baseline profile names classes by hand: a renamed one would silently be compiled at first use again. */
package com.limelight;

import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public class BaselineProfileTest {
    /** A method rule or a class rule on a class of the app, by its whole name or the start of it. */
    private static final Pattern RULE = Pattern.compile(
            "(?:HSPL(com/limelight/[\\w/]+)(?:;|/?\\*\\*)->\\*\\*\\(\\*\\*\\)\\*\\*|L(com/limelight/[\\w/]+?)/?\\*\\*;)");

    @Test
    public void everyRuleNamesClassesThatExist() throws Exception {
        List<String> missing = new ArrayList<>();
        int rules = 0;
        for (String line : Files.readAllLines(new File("src/main/baselineProfiles/baseline-prof.txt").toPath(), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            rules++;
            Matcher rule = RULE.matcher(line);
            assertTrue("not a rule: " + line, rule.matches());
            String name = rule.group(1) != null ? rule.group(1) : rule.group(2);
            if (!exists(name, line.contains(name + ";"))) missing.add(line);
        }
        assertTrue("no rules", rules > 0);
        assertTrue("no such classes: " + missing, missing.isEmpty());
    }

    private static boolean exists(String name, boolean whole) {
        File at = new File("src/main/java", name);
        if (new File(at.getPath() + ".java").isFile()) return true;
        if (whole) return false;
        if (at.isDirectory()) return true;
        String[] beside = at.getParentFile().list((dir, file) -> file.startsWith(at.getName()) && file.endsWith(".java"));
        return beside != null && beside.length > 0;
    }
}
