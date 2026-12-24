package pt.davidpires.caviar

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import pt.davidpires.caviar.data.api.dto.NotificationDto
import pt.davidpires.caviar.push.planSync

class NotificationSyncLogicTest {
    private fun note(id: String, at: String, readAt: String? = null) =
        NotificationDto(id = id, title = id, body = "", readAt = readAt, createdAt = at)

    private fun at(second: Int) = "2026-07-01T10:00:%02dZ".format(second)

    @Test
    fun `shows new ones oldest first and advances the cursor`() {
        val plan = planSync(listOf(note("c", at(3)), note("b", at(2)), note("a", at(1))), at(1))
        assertEquals(listOf("b", "c"), plan.show.map { it.id })
        assertEquals(at(3), plan.cursor)
        assertTrue("nothing twice", planSync(listOf(note("c", at(3)), note("b", at(2))), plan.cursor).show.isEmpty())
    }

    @Test
    fun `keeps the cursor when there is nothing new`() {
        assertEquals(at(5), planSync(emptyList(), at(5)).cursor)
        assertEquals(at(5), planSync(listOf(note("a", at(1))), at(5)).cursor)
        assertNull(planSync(emptyList(), null).cursor)
    }

    @Test
    fun `compares times, not text`() {
        val plan = planSync(listOf(note("a", "2026-07-01T10:00:00.5Z")), "2026-07-01T10:00:00Z")
        assertEquals(listOf("a"), plan.show.map { it.id })
    }

    @Test
    fun `the first sync shows only the latest`() {
        val plan = planSync((1..9).map { note("n$it", at(it)) }, null)
        assertEquals(listOf("n5", "n6", "n7", "n8", "n9"), plan.show.map { it.id })
        assertEquals(at(9), plan.cursor)
    }

    @Test
    fun `skips read, repeated and unreadable ones`() {
        val list = listOf(note("a", at(1), readAt = at(2)), note("b", at(3)), note("b", at(3)), note("c", "soon"))
        assertEquals(listOf("b"), planSync(list, null).show.map { it.id })
    }
}
