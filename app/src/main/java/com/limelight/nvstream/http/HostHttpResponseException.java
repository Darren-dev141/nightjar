package com.limelight.nvstream.http;

import java.io.IOException;

/**
 * {@link IOException} carrying a non-OK status code and message returned by a host's HTTP or
 * HTTPS endpoint.
 */
public class HostHttpResponseException extends IOException {
    private static final long serialVersionUID = 1543508830807804222L;
    
    private int errorCode;
    private String errorMsg;
    private final String refusal;
    
    public HostHttpResponseException(int errorCode, String errorMsg) {
        this(errorCode, errorMsg, "");
    }

    /** {@code refusal} is the reason the PC names for a refused launch; empty for any other answer, and from an older PC. */
    public HostHttpResponseException(int errorCode, String errorMsg, String refusal) {
        this.errorCode = errorCode;
        this.errorMsg = errorMsg;
        this.refusal = refusal;
    }

    /** This device came back by itself, and another account is signed in to Windows now. */
    public boolean isOtherAccount() {
        // rubylight_protocol::session_switch::OTHER_ACCOUNT
        return "other_account".equals(refusal);
    }
    
    public int getErrorCode() {
        return errorCode;
    }
    
    public String getErrorMessage() {
        return errorMsg;
    }
    
    @Override
    public String getMessage() {
        return "Host PC returned error: "+errorMsg+" (Error code: "+errorCode+")";
    }
}
