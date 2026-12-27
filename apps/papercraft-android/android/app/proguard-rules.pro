-keepclasseswithmembernames class * {
    native <methods>;
}

-keep class ink.papercraft.app.MainActivity {
    public void onRustBridgeReady();
    public int getSmallestScreenWidthDp();
    public void openDocumentPicker(java.lang.String, java.lang.String, boolean);
    public void openImagePicker();
    public void saveStagedDocument(java.lang.String, java.lang.String, java.lang.String);
    public void saveDocumentBytes(java.lang.String, java.lang.String, byte[]);
    public void printPdfBytes(java.lang.String, byte[], int, boolean);
    public void openExternalUrl(java.lang.String);
    public java.lang.String readClipboardText();
    public void writeClipboardText(java.lang.String);
    public void syncTextInputSession(long, java.lang.String, int, int, int);
    public void setFullscreen(boolean);
    public void setSystemBackEnabled(boolean);
    public void performDefaultSystemBack();
}

-keep class com.google.androidgamesdk.** { *; }
