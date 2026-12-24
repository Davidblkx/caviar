package pt.davidpires.caviar

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget.Companion.fromExtras

class DeepLinkParserTest {
    @Test
    fun `maps links to targets`() {
        assertEquals(DeepLinkTarget.Job("1"), fromExtras("job", "1", "n"))
        assertEquals(DeepLinkTarget.Invoice("1"), fromExtras("invoice", "1", "n"))
        assertEquals(DeepLinkTarget.Package("1"), fromExtras("package", "1", null))
        assertEquals(DeepLinkTarget.Event("1"), fromExtras("event", "1", null))
    }

    @Test
    fun `falls back to the notification, then the inbox`() {
        assertEquals(DeepLinkTarget.Notification("n"), fromExtras(null, null, "n"))
        assertEquals(DeepLinkTarget.Notification("n"), fromExtras("hologram", "1", "n"))
        assertEquals(DeepLinkTarget.Notification("n"), fromExtras("job", " ", "n"))
        assertEquals(DeepLinkTarget.Inbox, fromExtras("job", null, null))
        assertNull("not from a notification", fromExtras(null, null, null))
    }

    @Test
    fun `a newer link is not consumed with an older one`() {
        val bus = DeepLinkBus()
        bus.open(DeepLinkTarget.Job("1"))
        bus.open(DeepLinkTarget.Job("2"))
        bus.consume(DeepLinkTarget.Job("1"))
        assertEquals(DeepLinkTarget.Job("2"), bus.target.value)
        bus.consume(DeepLinkTarget.Job("2"))
        assertNull(bus.target.value)
    }
}
