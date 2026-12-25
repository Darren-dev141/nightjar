package com.limelight.grid;

import static org.junit.Assert.assertEquals;

import com.limelight.grid.PcGridAdapter.RowState;

import org.junit.Test;

/** Every PC that is up has the same ruby action; a PC that is away or still being looked at does not (nightjar#445). */
public class PcLeadActionTest {
    @Test
    public void everyPcThatIsUpHasTheRubyActionAndNoOtherDoes() {
        for (RowState state : RowState.values()) {
            boolean up = state == RowState.RUNNING || state == RowState.READY || state == RowState.NOT_PAIRED;
            assertEquals(state.name(), up, PcGridAdapter.leads(state));
        }
    }
}
